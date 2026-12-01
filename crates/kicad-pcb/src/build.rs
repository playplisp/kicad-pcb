//! Boards from code: place footprints from `.kicad_mod` files, set pad nets, draw board graphics such as the
//! Edge.Cuts outline. Tree edits like those in `edit` and `place`: pending model edits are written first, the
//! board is read again after.

use crate::dump::Point;
use crate::model::Board;
use crate::place::{flip_list, rotate_list};
use crate::sexpr::{self, Atom, Document, List, Node};
use crate::writer::new_uuid;
use crate::{Error, Result};

fn err(msg: impl Into<String>) -> Error {
    Error::Model(msg.into())
}

/// Where a new footprint goes: position (nm), rotation and side. The rotation is the orientation KiCad shows (degrees,
/// counter-clockwise on screen). On the back, rotation 0 is the front footprint mirrored top to bottom, as in KiCad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub position: Point,
    pub rotation: f64,
    pub back: bool,
}

/// What a footprint swap could not carry over by pad number.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SwapReport {
    /// Old pads, as (number, net), whose number the new footprint lacks: their nets are gone from it.
    pub dropped: Vec<(String, String)>,
    /// Pad numbers of the new footprint that no old pad had: they are unconnected.
    pub unmatched: Vec<String>,
}

/// Lists of a placed footprint that tie it to the schematic and survive a swap.
const KEPT_ON_SWAP: [&str; 5] = ["path", "sheetname", "sheetfile", "locked", "placed"];

/// Lists a swap takes from the old footprint, as KiCad's Change Footprint does with its reset options off:
/// fabrication attributes (DNP and the exclusions included), clearance overrides and 3D models.
const KEPT_FROM_OLD: [&str; 10] = [
    "attr",
    "solder_mask_margin",
    "solder_paste_margin",
    "solder_paste_ratio",
    "solder_paste_margin_ratio",
    "clearance",
    "zone_connect",
    "thermal_width",
    "thermal_gap",
    "model",
];

/// The lists in a footprint that carry their own uuid on a board.
const WITH_UUID: [&str; 13] = [
    "property",
    "fp_text",
    "fp_text_box",
    "fp_line",
    "fp_arc",
    "fp_circle",
    "fp_rect",
    "fp_poly",
    "fp_curve",
    "pad",
    "zone",
    "dimension",
    "group",
];

/// Lists a library footprint holds that a board's footprint does not.
const LIBRARY_ONLY: [&str; 3] = ["version", "generator", "generator_version"];

impl Board {
    /// The file's style for new items: `(uuid ..)` (KiCad 8 and later) or `(tstamp ..)`.
    fn uuid_node(&self) -> Node {
        // As the writer: KiCad writes (tstamp bare-id) until 20231212.
        if self.version.unwrap_or(0) >= 20231212 {
            Node::list("uuid", vec![Atom::string(&new_uuid())])
        } else {
            Node::list("tstamp", vec![Atom::symbol(new_uuid())])
        }
    }

    /// Whether the file names nets in items (KiCad 10) instead of by code with a net table.
    fn nets_by_name(&self) -> bool {
        self.net_codes.is_empty()
            && self
                .doc
                .root()
                .is_some_and(|r| r.children("net").next().is_none())
    }

    /// The `(net ..)` list for an item on `net`, adding the net to the net table when the file has one and the
    /// net is new.
    fn net_node(&self, doc: &mut Document, net: &str) -> Result<Node> {
        if self.nets_by_name() {
            return Ok(Node::list("net", vec![Atom::string(net)]));
        }
        let root = doc.root_mut().ok_or_else(|| err("no top-level list"))?;
        let mut last = None;
        let mut max = 0;
        for (i, n) in root.items.iter().enumerate() {
            let Some(l) = n.as_list().filter(|l| l.head() == Some("net")) else {
                continue;
            };
            last = Some(i);
            let code = l.arg(0).and_then(Atom::as_i64).unwrap_or(0);
            max = max.max(code);
            if l.arg(1).is_some_and(|a| a.text() == net) {
                return Ok(Node::list(
                    "net",
                    vec![Atom::symbol(code.to_string()), Atom::string(net)],
                ));
            }
        }
        let code = max + 1;
        let entry = Node::list(
            "net",
            vec![Atom::symbol(code.to_string()), Atom::string(net)],
        );
        let indent = root.child_indent().unwrap_or("").to_string();
        let at = last.map_or(root.items.len(), |i| i + 1);
        root.insert_child(at, entry.clone(), &indent);
        Ok(entry)
    }

    fn copper_count(&self) -> usize {
        self.layers
            .iter()
            .filter(|l| l.name.ends_with(".Cu"))
            .count()
    }

    /// A `.kicad_mod` file's footprint, ready for this board: named `lib_id`, library-only lists dropped, a new
    /// uuid for it and every item in it, placed at the origin on the front.
    fn library_node(&self, lib_id: &str, kicad_mod: &str) -> Result<Node> {
        let lib = sexpr::parse(kicad_mod).map_err(|e| Error::Parse {
            offset: e.offset,
            message: format!(".kicad_mod: {}", e.message),
        })?;
        let mut node = lib
            .nodes
            .into_iter()
            .find(|n| matches!(n.head(), Some("footprint" | "module")))
            .ok_or_else(|| err(".kicad_mod holds no footprint"))?;
        let mod_version = node
            .as_list()
            .and_then(|l| l.child("version"))
            .and_then(|v| v.arg(0))
            .and_then(Atom::as_i64);
        if let (Some(m), Some(b)) = (mod_version, self.version) {
            if m > b {
                return Err(err(format!(
                    ".kicad_mod is version {m}, newer than the board's {b}: KiCad could not read the result"
                )));
            }
        }
        let fp = node.as_list_mut().unwrap();
        fp.items[1].kind = sexpr::Kind::Atom(Atom::string(lib_id));
        fp.items
            .retain(|n| !n.head().is_some_and(|h| LIBRARY_ONLY.contains(&h)));
        // Placement and the footprint's own uuid, after its layer.
        fp.items
            .retain(|n| !matches!(n.head(), Some("at" | "uuid" | "tstamp")));
        let li = fp
            .items
            .iter()
            .position(|n| n.head() == Some("layer"))
            .map_or(2, |i| i + 1);
        let ind = "\t";
        fp.insert_child(li, self.uuid_node(), ind);
        fp.insert_child(
            li + 1,
            Node::list("at", vec![Atom::symbol("0"), Atom::symbol("0")]),
            ind,
        );
        // New uuids, remembering old to new for the groups' member lists.
        let mut renamed: Vec<(String, String)> = Vec::new();
        for n in fp.items.iter_mut().skip(1) {
            let Some(l) = n.as_list_mut() else { continue };
            if !l.head().is_some_and(|h| WITH_UUID.contains(&h)) {
                continue;
            }
            let old = l
                .items
                .iter()
                .find(|c| matches!(c.head(), Some("uuid" | "tstamp")))
                .and_then(|c| c.as_list())
                .and_then(|c| c.arg(0))
                .map(|a| a.text());
            l.items
                .retain(|c| !matches!(c.head(), Some("uuid" | "tstamp")));
            let id = self.uuid_node();
            if let Some(o) = old {
                let new = id
                    .as_list()
                    .and_then(|x| x.arg(0))
                    .map(|a| a.text())
                    .unwrap_or_default();
                renamed.push((o, new));
            }
            l.items.push(Node {
                pre: " ".into(),
                ..id
            });
            // A library pad's own net means nothing on this board.
            if l.head() == Some("pad") {
                l.items.retain(|c| c.head() != Some("net"));
            }
        }
        for g in fp.items.iter_mut().skip(1) {
            let Some(members) = g
                .as_list_mut()
                .filter(|l| l.head() == Some("group"))
                .and_then(|l| l.child_mut("members"))
            else {
                continue;
            };
            for a in members.items.iter_mut().skip(1) {
                let Some(t) = a.as_atom().map(|x| (x.text(), x.is_quoted())) else {
                    continue;
                };
                if let Some((_, new)) = renamed.iter().find(|(o, _)| *o == t.0) {
                    a.kind = sexpr::Kind::Atom(if t.1 {
                        Atom::string(new)
                    } else {
                        Atom::symbol(new.clone())
                    });
                }
            }
        }
        Ok(node)
    }

    /// Place a footprint from a `.kicad_mod` file's text. `lib_id` names it (`Library:Name`); `reference`
    /// becomes its Reference; `nets` gives pad numbers their nets (other pads stay unconnected). Every item
    /// gets a new uuid. Returns the footprint's index in [`Board::footprints`].
    pub fn add_footprint(
        &mut self,
        lib_id: &str,
        kicad_mod: &str,
        reference: &str,
        at: Placement,
        nets: &[(&str, &str)],
    ) -> Result<usize> {
        if self.footprints.iter().any(|f| f.reference == reference) {
            return Err(err(format!("reference {reference:?} is taken")));
        }
        self.commit()?;
        if !at.rotation.is_finite() {
            return Err(err(format!(
                "cannot place a footprint at {} degrees",
                at.rotation
            )));
        }
        let mut node = self.library_node(lib_id, kicad_mod)?;
        if !set_reference(node.as_list_mut().unwrap(), reference) {
            return Err(err(
                ".kicad_mod has no Reference field to name the footprint by",
            ));
        }
        let mut doc = self.doc.clone();
        let copper = self.copper_count();
        // Pad nets.
        for (pad, net) in nets {
            let net_node = self.net_node(&mut doc, net)?;
            let fp = node.as_list_mut().unwrap();
            let mut found = false;
            for n in fp.items.iter_mut().skip(1) {
                let Some(l) = n.as_list_mut() else { continue };
                if l.head() == Some("pad") && l.arg(0).is_some_and(|a| a.text() == *pad) {
                    set_pad_net(l, net_node.clone());
                    found = true;
                }
            }
            if !found {
                return Err(err(format!("the footprint has no pad {pad:?}")));
            }
        }
        // Into the board, after the last footprint (or before the first track).
        let root = doc.root_mut().ok_or_else(|| err("no top-level list"))?;
        let indent = root.child_indent().unwrap_or("").to_string();
        let pos = root
            .items
            .iter()
            .rposition(|n| matches!(n.head(), Some("footprint" | "module")))
            .map(|i| i + 1)
            .or_else(|| {
                root.items.iter().position(|n| {
                    matches!(
                        n.head(),
                        Some("segment" | "arc" | "via" | "zone" | "group" | "embedded_fonts")
                    )
                })
            })
            .unwrap_or(root.items.len());
        root.insert_child(pos, node, &indent);
        place_list(root.items[pos].as_list_mut().unwrap(), copper, at)?;
        self.reload(doc)?;
        self.footprint_index(reference)
    }

    /// Replace footprint `i` with the footprint of a `.kicad_mod` file, as KiCad 10's "Change Footprint" does with
    /// its reset options off. From the file: pads, drawings and the library's own fields. From the old footprint:
    /// uuid, position, side, rotation, lock and placed flags, schematic link, every field (Reference, Value and
    /// the rest, with their text, layer, look and position), user texts, attributes (DNP and the BOM and
    /// position-file exclusions), clearance overrides and 3D models. Each new pad on copper with a number takes
    /// the net, pin function and pin type of the first old copper pad with that number; other pads are left
    /// unconnected. The report lists what did not match.
    pub fn swap_footprint(
        &mut self,
        i: usize,
        lib_id: &str,
        kicad_mod: &str,
    ) -> Result<SwapReport> {
        let old = self
            .footprints
            .get(i)
            .ok_or_else(|| err(format!("no footprint {i}")))?
            .clone();
        self.commit()?;
        let n = self.footprints[i]
            .node
            .ok_or_else(|| err("footprint not written"))?;
        let mut node = self.library_node(lib_id, kicad_mod)?;
        let mut doc = self.doc.clone();
        let root = doc.root_mut().ok_or_else(|| err("no top-level list"))?;
        let old_fp = root.items[n]
            .as_list()
            .ok_or_else(|| err("footprint node not found"))?
            .clone();

        // Pads, in the library's frame: placing turns them with the footprint.
        let fp = node.as_list_mut().unwrap();
        let old_copper: Vec<&List> = old_fp
            .children("pad")
            .filter(|p| on_copper(p) && pad_number(p).is_some())
            .collect();
        let mut report = SwapReport::default();
        let mut matched: Vec<String> = Vec::new();
        for c in fp.items.iter_mut().skip(1) {
            let Some(l) = c.as_list_mut().filter(|l| l.head() == Some("pad")) else {
                continue;
            };
            l.items
                .retain(|x| !matches!(x.head(), Some("net" | "pinfunction" | "pintype")));
            let Some(num) = pad_number(l).filter(|_| on_copper(l)) else {
                continue;
            };
            match old_copper
                .iter()
                .find(|p| pad_number(p).as_deref() == Some(&num))
            {
                Some(model) => {
                    if let Some(net) = model.items.iter().find(|x| x.head() == Some("net")) {
                        set_pad_net(l, net.clone());
                    }
                    for head in ["pinfunction", "pintype"] {
                        if let Some(x) = model.items.iter().find(|x| x.head() == Some(head)) {
                            set_pad_item(l, x.clone());
                        }
                    }
                    matched.push(num);
                }
                None => {
                    if !report.unmatched.contains(&num) {
                        report.unmatched.push(num);
                    }
                }
            }
        }
        for p in &old_copper {
            let num = pad_number(p).unwrap();
            let net = p
                .child("net")
                .and_then(|l| l.args().last().and_then(|a| a.as_atom()).map(|a| a.text()))
                .unwrap_or_default();
            if !net.is_empty()
                && !matched.contains(&num)
                && !report.dropped.iter().any(|(x, _)| *x == num)
            {
                report.dropped.push((num, net));
            }
        }

        // The library's own copies of what the old footprint keeps, before placing (the old ones are placed).
        let old_fields: Vec<String> = old_fp
            .items
            .iter()
            .filter_map(|x| x.as_list().and_then(field_name))
            .collect();
        let old_texts: Vec<String> = old_fp
            .children("fp_text")
            .filter(|l| field_name(l).is_none())
            .filter_map(|l| l.arg(1).map(|a| a.text()))
            .collect();
        fp.items.retain(|x| {
            let Some(l) = x.as_list() else { return true };
            if field_name(l).is_some_and(|f| old_fields.contains(&f)) {
                return false;
            }
            if l.head() == Some("fp_text")
                && l.arg(1).is_some_and(|a| old_texts.contains(&a.text()))
            {
                return false;
            }
            !l.head()
                .is_some_and(|h| KEPT_FROM_OLD.contains(&h) || KEPT_ON_SWAP.contains(&h))
        });
        fp.items.retain(|x| {
            !x.as_atom()
                .is_some_and(|a| matches!(a.raw.as_ref(), "locked" | "placed"))
        });
        let pre = root.items[n].pre.clone();
        root.items[n] = Node { pre, ..node };
        let copper = self.copper_count();
        let fp = root.items[n].as_list_mut().unwrap();
        place_list(
            fp,
            copper,
            Placement {
                position: old.position,
                rotation: old.rotation,
                back: old.back,
            },
        )?;

        // Then the old footprint's items, already where they belong.
        if let (Some(u), Some(j)) = (
            old_fp
                .items
                .iter()
                .find(|n| matches!(n.head(), Some("uuid" | "tstamp"))),
            fp.items
                .iter()
                .position(|n| matches!(n.head(), Some("uuid" | "tstamp"))),
        ) {
            fp.items[j] = Node {
                pre: fp.items[j].pre.clone(),
                ..u.clone()
            };
        }
        for a in old_fp.items.iter().skip(2) {
            if a.as_atom()
                .is_some_and(|x| matches!(x.raw.as_ref(), "locked" | "placed"))
            {
                fp.items.insert(2, a.clone());
            }
        }
        let indent = fp.child_indent().unwrap_or("\t").to_string();
        let mut k = fp
            .items
            .iter()
            .position(|n| n.head() == Some("at"))
            .map_or(fp.items.len(), |j| j + 1);
        for c in old_fp.items.iter().skip(1) {
            let Some(l) = c.as_list() else { continue };
            let kept = l.head().is_some_and(|h| {
                KEPT_ON_SWAP.contains(&h) || KEPT_FROM_OLD.contains(&h) && h != "model"
            }) || field_name(l).is_some()
                || l.head() == Some("fp_text");
            if kept {
                fp.insert_child(k.min(fp.items.len()), c.clone(), &indent);
                k += 1;
            }
        }
        for c in old_fp.items.iter().filter(|x| x.head() == Some("model")) {
            let at = fp.items.len();
            fp.insert_child(at, c.clone(), &indent);
        }
        // An old footprint with no Reference field still had a reference (KiCad makes the field on load).
        if !old_fields.iter().any(|f| f == "Reference") {
            set_reference(fp, &old.reference);
        }
        self.reload(doc)?;
        Ok(report)
    }

    /// Set the nets of footprint `i`'s pads by pad number (every pad with that number).
    pub fn set_pad_nets(&mut self, i: usize, nets: &[(&str, &str)]) -> Result<()> {
        self.commit()?;
        let n = self
            .footprints
            .get(i)
            .and_then(|f| f.node)
            .ok_or_else(|| err(format!("no footprint {i}")))?;
        let mut doc = self.doc.clone();
        // New nets go into the net table, which comes before the footprints: shift the footprint's index.
        let len = |d: &Document| d.root().map_or(0, |r| r.items.len());
        let before = len(&doc);
        let mut net_nodes = Vec::new();
        for (_, net) in nets {
            net_nodes.push(self.net_node(&mut doc, net)?);
        }
        let n = n + (len(&doc) - before);
        let fp = doc
            .root_mut()
            .and_then(|r| r.items.get_mut(n))
            .and_then(|x| x.as_list_mut())
            .filter(|l| matches!(l.head(), Some("footprint" | "module")))
            .ok_or_else(|| err("footprint node not found"))?;
        for ((pad, _), net_node) in nets.iter().zip(net_nodes) {
            let mut found = false;
            for c in fp.items.iter_mut().skip(1) {
                let Some(l) = c.as_list_mut() else { continue };
                if l.head() == Some("pad") && l.arg(0).is_some_and(|a| a.text() == *pad) {
                    set_pad_net(l, net_node.clone());
                    found = true;
                }
            }
            if !found {
                return Err(err(format!("footprint {i} has no pad {pad:?}")));
            }
        }
        self.reload(doc)
    }

    /// Draw a line on a board layer (`Edge.Cuts` for the outline). Width in nm.
    pub fn add_board_line(
        &mut self,
        layer: &str,
        start: Point,
        end: Point,
        width: i64,
    ) -> Result<()> {
        if start == end {
            return Err(err("a line needs two different ends"));
        }
        let pts = vec![("start", start), ("end", end)];
        self.add_board_graphic("gr_line", layer, pts, width)
    }

    /// Draw an arc through three points on a board layer.
    pub fn add_board_arc(
        &mut self,
        layer: &str,
        start: Point,
        mid: Point,
        end: Point,
        width: i64,
    ) -> Result<()> {
        let (u, v) = (
            [(mid[0] - start[0]) as i128, (mid[1] - start[1]) as i128],
            [(end[0] - start[0]) as i128, (end[1] - start[1]) as i128],
        );
        if u[0] * v[1] - u[1] * v[0] == 0 {
            return Err(err("an arc needs three points not on one line"));
        }
        let pts = vec![("start", start), ("mid", mid), ("end", end)];
        self.add_board_graphic("gr_arc", layer, pts, width)
    }

    /// A rectangular outline from four Edge.Cuts lines, corners `min` and `max`.
    pub fn add_outline_rect(&mut self, min: Point, max: Point, width: i64) -> Result<()> {
        if min[0] >= max[0] || min[1] >= max[1] {
            return Err(err("an outline needs min below max on both axes"));
        }
        let c = [min, [max[0], min[1]], max, [min[0], max[1]]];
        for k in 0..4 {
            self.add_board_line("Edge.Cuts", c[k], c[(k + 1) % 4], width)?;
        }
        Ok(())
    }

    fn add_board_graphic(
        &mut self,
        head: &str,
        layer: &str,
        pts: Vec<(&str, Point)>,
        width: i64,
    ) -> Result<()> {
        if !self.layers.iter().any(|l| l.name == layer) {
            return Err(err(format!("the board has no layer {layer:?}")));
        }
        if width <= 0 {
            return Err(err(format!(
                "a drawing needs a width above 0, not {width} nm"
            )));
        }
        if head == "gr_arc" && self.version.unwrap_or(0) < 20210925 {
            return Err(err("three-point arcs need a KiCad 6 file or newer"));
        }
        self.commit()?;
        let mut g = Node::list(head, vec![]);
        {
            let l = g.as_list_mut().unwrap();
            let mut push = |n: Node| {
                l.items.push(Node {
                    pre: " ".into(),
                    ..n
                })
            };
            for (k, p) in pts {
                push(Node::list(k, vec![Atom::mm(p[0]), Atom::mm(p[1])]));
            }
            if self.version.unwrap_or(0) >= 20211014 {
                let mut s = Node::list("stroke", vec![]);
                let sl = s.as_list_mut().unwrap();
                sl.items.push(Node {
                    pre: " ".into(),
                    ..Node::list("width", vec![Atom::mm(width)])
                });
                sl.items.push(Node {
                    pre: " ".into(),
                    ..Node::list("type", vec![Atom::symbol("default")])
                });
                push(s);
            } else {
                push(Node::list("width", vec![Atom::mm(width)]));
            }
            push(Node::list("layer", vec![Atom::string(layer)]));
            push(self.uuid_node());
        }
        let mut doc = self.doc.clone();
        let root = doc.root_mut().ok_or_else(|| err("no top-level list"))?;
        let indent = root.child_indent().unwrap_or("").to_string();
        // After the last board drawing, else after the last footprint, else at the end.
        let pos = root
            .items
            .iter()
            .rposition(|n| n.head().is_some_and(|h| h.starts_with("gr_")))
            .or_else(|| {
                root.items
                    .iter()
                    .rposition(|n| matches!(n.head(), Some("footprint" | "module")))
            })
            .map_or(root.items.len(), |i| i + 1);
        root.insert_child(pos, g, &indent);
        self.reload(doc)
    }
}

/// Put a footprint list that sits at the origin on the front where `at` says.
fn place_list(fp: &mut List, copper: usize, at: Placement) -> Result<()> {
    if at.back {
        flip_list(fp, copper)?;
    }
    let now = fp
        .child("at")
        .and_then(|a| a.arg(2))
        .and_then(Atom::as_f64)
        .unwrap_or(0.0);
    rotate_list(fp, at.rotation - now)?;
    // Move into place: the footprint's own (at), and its zones (board coordinates).
    crate::place::move_list(fp, at.position)
}

/// Give a footprint list its Reference (a KiCad 8+ field or the older `fp_text reference`).
fn set_reference(fp: &mut List, reference: &str) -> bool {
    let mut found = false;
    for n in fp.items.iter_mut().skip(1) {
        let Some(l) = n.as_list_mut() else { continue };
        let is_ref = match l.head() {
            Some("property") => l.arg(0).is_some_and(|a| a.text() == "Reference"),
            Some("fp_text") => l.arg(0).is_some_and(|a| a.raw == "reference"),
            _ => false,
        };
        if is_ref {
            if let Some(a) = l.items.get_mut(2) {
                a.kind = sexpr::Kind::Atom(Atom::string(reference));
                found = true;
            }
        }
    }
    found
}

/// Replace a pad's `(net ..)`, or add one before its `pinfunction`, `pintype` or `uuid`.
fn set_pad_net(pad: &mut List, net: Node) {
    set_pad_item(pad, net)
}

/// Replace a pad's list with the same head as `item` (`net`, `pinfunction`, `pintype`), or add it where KiCad
/// writes it: before the lists that follow it, `uuid` last.
fn set_pad_item(pad: &mut List, item: Node) {
    let head = item.head().unwrap_or_default().to_string();
    if let Some(i) = pad
        .items
        .iter()
        .position(|n| n.head() == Some(head.as_str()))
    {
        let pre = pad.items[i].pre.clone();
        pad.items[i] = Node { pre, ..item };
        return;
    }
    let later: &[&str] = match head.as_str() {
        "net" => &["pinfunction", "pintype", "uuid", "tstamp"],
        "pinfunction" => &["pintype", "uuid", "tstamp"],
        _ => &["uuid", "tstamp"],
    };
    let at = pad
        .items
        .iter()
        .position(|n| n.head().is_some_and(|h| later.contains(&h)))
        .unwrap_or(pad.items.len());
    let pre = pad
        .items
        .get(at)
        .or(pad.items.last())
        .map_or(" ".into(), |n| n.pre.clone());
    pad.items.insert(at, Node { pre, ..item });
}

/// A pad's number, when it has one (pads for holes or mask only often have none).
fn pad_number(pad: &List) -> Option<String> {
    pad.arg(0).map(|a| a.text()).filter(|t| !t.is_empty())
}

/// Whether a pad is on a copper layer (only those carry nets).
fn on_copper(pad: &List) -> bool {
    pad.child("layers").is_some_and(|l| {
        l.args()
            .iter()
            .any(|a| a.as_atom().is_some_and(|x| x.text().ends_with(".Cu")))
    })
}

/// The field a footprint list is, by name: a `property` (a plain one in older files too), or the older
/// `fp_text reference` and `fp_text value`.
fn field_name(l: &List) -> Option<String> {
    match l.head()? {
        "property" => l.arg(0).map(|a| a.text()),
        "fp_text" => match l.arg(0)?.raw.as_ref() {
            "reference" => Some("Reference".into()),
            "value" => Some("Value".into()),
            _ => None,
        },
        _ => None,
    }
}
