//! Edits made on the stored tree: footprint properties, texts, net names and net classes.
//!
//! The writer ([`crate::writer`]) turns model edits into tree patches. The edits here change what the model
//! does not hold field by field (a footprint's properties, a net's name everywhere it is written, the net class
//! a net belongs to), so they work on the tree itself. Each first writes the model's pending edits into the
//! tree, then edits the tree, then reads the board again, so the model always matches the tree afterwards. Object
//! indexes into the model's lists stay the same; the model's `node` values are refreshed.
//!
//! Every edit leaves the rest of the file byte for byte as it was. A net class assignment lives in the
//! `.kicad_pro` file for KiCad 7 and later; [`Board::project_text`] gives the edited project, and
//! [`crate::write_board`] writes it next to the board.

use crate::model::{legacy_overbar, legacy_text_vars, pattern_matches, Board};
use crate::sexpr::{Atom, Document, Kind, List, Node};
use crate::{Error, Result};

fn err(msg: impl Into<String>) -> Error {
    Error::Model(msg.into())
}

/// The first version whose footprints keep Reference, Value and the other fields as `(property ...)` with
/// their own position and effects (KiCad 8).
const FIELDS_VERSION: i64 = 20230620;

impl Board {
    /// Write the model's pending edits into the tree.
    pub(crate) fn commit(&mut self) -> Result<()> {
        let doc = crate::writer::apply(self)?;
        self.reload(doc)
    }

    /// Read the board again from `doc`, keeping the project text and whether it was edited.
    pub(crate) fn reload(&mut self, doc: Document) -> Result<()> {
        let project = self.project.clone();
        let edited = self.project_edited;
        *self = Board::from_doc(doc, &self.file_name, project.as_deref())?;
        self.project_edited = edited;
        Ok(())
    }

    /// The `.kicad_pro` text the board was read with, with the edits made here. `None` when there is no project.
    pub fn project_text(&self) -> Option<&str> {
        self.project.as_deref()
    }

    /// Whether an edit changed the project (`write_board` then writes it).
    pub fn project_edited(&self) -> bool {
        self.project_edited
    }

    /// The index in [`Board::footprints`] of the one footprint with this reference.
    pub fn footprint_index(&self, reference: &str) -> Result<usize> {
        let mut found = self
            .footprints
            .iter()
            .enumerate()
            .filter(|(_, f)| f.reference == reference)
            .map(|(i, _)| i);
        match (found.next(), found.next()) {
            (Some(i), None) => Ok(i),
            (None, _) => Err(err(format!("no footprint {reference:?}"))),
            (Some(_), Some(_)) => Err(err(format!("more than one footprint is {reference:?}"))),
        }
    }

    fn footprint_list(&self, reference: &str) -> Result<&List> {
        let n = self.footprints[self.footprint_index(reference)?]
            .node
            .ok_or_else(|| err(format!("footprint {reference:?} is not written yet")))?;
        self.doc
            .root()
            .and_then(|r| r.items.get(n))
            .and_then(Node::as_list)
            .ok_or_else(|| err("footprint node not found"))
    }

    /// A footprint's properties as (name, value), in file order: Reference and Value first when the file keeps
    /// them as `fp_text` (KiCad 7 and older), then every `(property ...)`.
    pub fn properties(&self, reference: &str) -> Result<Vec<(String, String)>> {
        let fp = self.footprint_list(reference)?;
        let mut out = Vec::new();
        for l in fp.children("fp_text") {
            let key = match l.arg(0).map(|a| a.raw.as_str()) {
                Some("reference") => "Reference",
                Some("value") => "Value",
                _ => continue,
            };
            let value = l.arg(1).map(Atom::text).unwrap_or_default();
            out.push((key.to_string(), self.text(value)));
        }
        for l in fp.children("property") {
            if let (Some(k), Some(v)) = (l.arg(0), l.arg(1)) {
                out.push((k.text(), self.text(v.text())));
            }
        }
        Ok(out)
    }

    /// One property of a footprint (`Reference`, `Value`, `LCSC`, `MPN`, ...).
    pub fn property(&self, reference: &str, key: &str) -> Result<Option<String>> {
        Ok(self
            .properties(reference)?
            .into_iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v))
    }

    fn text(&self, s: String) -> String {
        legacy_overbar(self.version, s)
    }

    /// Set a footprint's property, adding it (hidden, on the footprint's Fab layer, as KiCad adds a field) when
    /// the footprint has none of that name. Setting `Reference` renames the footprint.
    pub fn set_property(&mut self, reference: &str, key: &str, value: &str) -> Result<()> {
        self.set_properties(&[(reference, key, value)])
    }

    /// [`Board::set_property`] for many (reference, name, value) at once, with one read of the board at the end
    /// instead of one per property. References are the ones the board has before these edits.
    pub fn set_properties(&mut self, edits: &[(&str, &str, &str)]) -> Result<()> {
        self.commit()?;
        let fields = self.version.unwrap_or(0) >= FIELDS_VERSION;
        let hide_list = self.version.unwrap_or(0) >= 20231212;
        // A new reference must stay unique: no other footprint may end up with it (renames in this batch included).
        let mut finals: Vec<&str> = self
            .footprints
            .iter()
            .map(|f| f.reference.as_str())
            .collect();
        let mut renamed = Vec::new();
        for (reference, key, value) in edits {
            if *key == "Reference" {
                let i = self.footprint_index(reference)?;
                finals[i] = value;
                renamed.push(i);
            }
        }
        for &i in &renamed {
            if finals
                .iter()
                .enumerate()
                .any(|(j, r)| j != i && *r == finals[i])
            {
                return Err(err(format!(
                    "reference {:?} would not be unique",
                    finals[i]
                )));
            }
        }
        let mut doc = self.doc.clone();
        for (reference, key, value) in edits {
            let i = self.footprint_index(reference)?;
            let n = self.footprints[i]
                .node
                .ok_or_else(|| err("footprint not written"))?;
            set_field(&mut doc, n, key, value, fields, hide_list)?;
        }
        self.reload(doc)
    }
    /// Remove a property from a footprint. Reference and Value cannot be removed. Returns whether it was there.
    pub fn remove_property(&mut self, reference: &str, key: &str) -> Result<bool> {
        if key == "Reference" || key == "Value" {
            return Err(err(format!("{key} cannot be removed")));
        }
        self.commit()?;
        let i = self.footprint_index(reference)?;
        let n = self.footprints[i]
            .node
            .ok_or_else(|| err("footprint not written"))?;
        let mut doc = self.doc.clone();
        let fp = doc
            .root_mut()
            .and_then(|r| r.items[n].as_list_mut())
            .ok_or_else(|| err("footprint node not found"))?;
        let Some(j) = fp.items.iter().position(|n| {
            n.as_list().is_some_and(|l| {
                l.head() == Some("property") && l.arg(0).is_some_and(|a| a.text() == key)
            })
        }) else {
            return Ok(false);
        };
        fp.items.remove(j);
        self.reload(doc)?;
        Ok(true)
    }

    /// Rename a net everywhere the board writes it: the net table, pads, tracks, arcs, vias, zones and the
    /// board's own net classes, plus the net's class assignment in the project. The new name must be free.
    pub fn rename_net(&mut self, old: &str, new: &str) -> Result<()> {
        if old.is_empty() || new.is_empty() {
            return Err(err("a net name cannot be empty"));
        }
        if old == new {
            return Ok(());
        }
        self.commit()?;
        if !self.has_net(old) {
            return Err(err(format!("no net {old:?}")));
        }
        if self.has_net(new) {
            return Err(err(format!("net {new:?} exists already")));
        }
        let version = self.version;
        let mut doc = self.doc.clone();
        let mut count = 0;
        for n in &mut doc.nodes {
            rename_in(
                n,
                &|s: &str| legacy_overbar(version, s.to_string()) == old,
                new,
                &mut count,
            );
        }
        if count == 0 {
            return Err(err(format!("net {old:?} is not written anywhere")));
        }
        if let Some(text) = &self.project {
            let mut v: serde_json::Value =
                serde_json::from_str(text).map_err(|e| err(format!(".kicad_pro: {e}")))?;
            let ns = &mut v["net_settings"];
            let mut changed = false;
            if let Some(a) = ns
                .get_mut("netclass_assignments")
                .and_then(|a| a.as_object_mut())
            {
                // A stale assignment for the new name would otherwise put the renamed net in its class.
                changed |= a.remove(new).is_some();
                if let Some(c) = a.remove(old) {
                    a.insert(new.to_string(), c);
                    changed = true;
                }
            }
            // A pattern that names the net exactly follows it; a wildcard or regular expression that matched the
            // old name must match the new one too, or the net would change class without being asked to.
            if let Some(pats) = ns
                .get_mut("netclass_patterns")
                .and_then(|p| p.as_array_mut())
            {
                for p in pats {
                    let Some(pat) = p.get("pattern").and_then(|x| x.as_str()).map(String::from)
                    else {
                        continue;
                    };
                    if pat == old {
                        p["pattern"] = serde_json::Value::String(new.to_string());
                        changed = true;
                    } else if pattern_matches(&pat, old) != pattern_matches(&pat, new) {
                        return Err(err(format!(
                            "net class pattern {pat:?} matches only one of {old:?} and {new:?}; \
                             the rename would change the net's class"
                        )));
                    }
                }
            }
            if let Some(classes) = ns.get_mut("classes").and_then(|c| c.as_array_mut()) {
                for c in classes {
                    if let Some(nets) = c.get_mut("nets").and_then(|n| n.as_array_mut()) {
                        for x in nets.iter_mut().filter(|x| x.as_str() == Some(old)) {
                            *x = serde_json::Value::String(new.to_string());
                            changed = true;
                        }
                    }
                }
            }
            if changed {
                self.project = Some(project_json(&v)?);
                self.project_edited = true;
            }
        }
        self.reload(doc)
    }

    /// Whether the board has a net of this name.
    pub fn has_net(&self, name: &str) -> bool {
        self.nets.contains_key(name) || self.net_codes.values().any(|n| n == name)
    }

    /// Put a net in a net class (its explicit assignment; KiCad 8 and later still add pattern matches). The
    /// class must exist. Old boards keep classes in the board (`(net_class ... (add_net ...))`); newer ones in
    /// the project, which must then have been read with the board.
    pub fn set_net_class(&mut self, net: &str, class: &str) -> Result<()> {
        self.commit()?;
        if !self.has_net(net) {
            return Err(err(format!("no net {net:?}")));
        }
        if !self.net_classes.iter().any(|c| c.name == class) {
            return Err(err(format!("no net class {class:?}")));
        }
        let root = self.doc.root().ok_or_else(|| err("no top-level list"))?;
        if root.children("net_class").next().is_some() {
            return self.set_board_net_class(net, class);
        }
        let text = self
            .project
            .as_deref()
            .ok_or_else(|| err("net classes live in the .kicad_pro, which was not read"))?;
        let mut v: serde_json::Value =
            serde_json::from_str(text).map_err(|e| err(format!(".kicad_pro: {e}")))?;
        let ns = v
            .get_mut("net_settings")
            .and_then(|n| n.as_object_mut())
            .ok_or_else(|| err(".kicad_pro has no net_settings"))?;
        // KiCad 6 (net_settings format 2 and older): each class lists its nets. KiCad 7 moved them to
        // netclass_assignments (format 3), and a project KiCad 7 saved keeps that even for an older board.
        let kicad6 = ns
            .get("meta")
            .and_then(|m| m.get("version"))
            .and_then(|v| v.as_i64())
            .is_some_and(|v| v <= 2)
            || ns
                .get("classes")
                .and_then(|c| c.as_array())
                .is_some_and(|cs| cs.iter().any(|c| c.get("nets").is_some()));
        if kicad6 {
            if let Some(a) = ns
                .get_mut("netclass_assignments")
                .and_then(|a| a.as_object_mut())
            {
                a.remove(net);
            }
            let classes = ns
                .get_mut("classes")
                .and_then(|c| c.as_array_mut())
                .ok_or_else(|| err(".kicad_pro has no net classes"))?;
            for c in classes {
                let is_target = c["name"] == class && class != "Default";
                let Some(obj) = c.as_object_mut() else {
                    continue;
                };
                if let Some(a) = obj.get_mut("nets").and_then(|n| n.as_array_mut()) {
                    a.retain(|x| x.as_str() != Some(net));
                }
                if is_target {
                    let nets = obj.entry("nets").or_insert_with(|| serde_json::json!([]));
                    if let Some(a) = nets.as_array_mut() {
                        a.push(serde_json::Value::String(net.to_string()));
                    }
                }
            }
        } else {
            let a = ns
                .entry("netclass_assignments")
                .or_insert(serde_json::Value::Null);
            if !a.is_object() {
                *a = serde_json::json!({});
            }
            let a = a.as_object_mut().unwrap();
            // KiCad 7 writes one class name, KiCad 8 and later a list.
            let as_string = match a.values().next() {
                Some(serde_json::Value::String(_)) => true,
                Some(_) => false,
                None => self.version.unwrap_or(0) < 20231212,
            };
            a.insert(
                net.to_string(),
                if as_string {
                    serde_json::json!(class)
                } else {
                    serde_json::json!([class])
                },
            );
        }
        self.project = Some(project_json(&v)?);
        self.project_edited = true;
        let doc = self.doc.clone();
        self.reload(doc)
    }

    /// KiCad 5 and 6 boards: move the net's `add_net` to the class's `net_class` list.
    fn set_board_net_class(&mut self, net: &str, class: &str) -> Result<()> {
        let version = self.version;
        let mut doc = self.doc.clone();
        let root = doc.root_mut().ok_or_else(|| err("no top-level list"))?;
        let indent = root.child_indent().unwrap_or("").to_string();
        let mut target = None;
        for (i, n) in root.items.iter_mut().enumerate() {
            let Some(l) = n.as_list_mut().filter(|l| l.head() == Some("net_class")) else {
                continue;
            };
            if l.arg(0).is_some_and(|a| a.text() == class) {
                target = Some(i);
            }
            l.items.retain(|x| {
                !x.as_list().is_some_and(|a| {
                    a.head() == Some("add_net")
                        && a.arg(0)
                            .is_some_and(|s| legacy_overbar(version, s.text()) == net)
                })
            });
        }
        let i = target.ok_or_else(|| err(format!("net class {class:?} is not in the board")))?;
        let l = root.items[i].as_list_mut().unwrap();
        l.push_child(Node::list("add_net", vec![Atom::string(net)]), &indent);
        self.reload(doc)
    }
}

/// A text on the board or in a footprint ([`Board::texts`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextItem {
    /// The item's uuid; `None` in old files that gave texts none (then only [`Board::replace_text`] reaches it).
    pub uuid: Option<String>,
    /// The footprint's reference for a footprint text.
    pub footprint: Option<String>,
    /// `gr_text`, `gr_text_box`, `fp_text user`, `fp_text value` (the Value field of KiCad 7 and older files)
    /// or `fp_text_box`.
    pub kind: String,
    pub layer: String,
    /// The text as KiCad shows it after loading (`%R` read as `${REFERENCE}`, old overbars converted).
    pub text: String,
}

const BOARD_TEXTS: [&str; 2] = ["gr_text", "gr_text_box"];
const FOOTPRINT_TEXTS: [&str; 2] = ["fp_text", "fp_text_box"];

/// The argument index of a text list's text: after `fp_text`'s kind and an unquoted `locked`.
fn text_arg(l: &List) -> Option<usize> {
    let skip = usize::from(l.head() == Some("fp_text"));
    l.args()
        .iter()
        .enumerate()
        .skip(skip)
        .find(|(_, n)| {
            n.as_atom()
                .is_some_and(|a| a.is_quoted() || a.raw != "locked")
        })
        .map(|(i, _)| i)
}

/// A text list's uuid (`uuid` or the older `tstamp`).
fn list_uuid(l: &List) -> Option<String> {
    l.child("uuid")
        .or_else(|| l.child("tstamp"))
        .and_then(|u| u.arg(0))
        .map(Atom::text)
}

/// Every editable text list in the tree, with its footprint's reference: board texts and footprint texts
/// other than the KiCad 7 reference (that one is the Reference field: [`Board::set_property`]).
fn for_each_text(doc: &mut Document, f: &mut dyn FnMut(Option<&str>, &mut List)) {
    let Some(root) = doc.root_mut() else {
        return;
    };
    for n in root.items.iter_mut().skip(1) {
        let Some(l) = n.as_list_mut() else {
            continue;
        };
        match l.head() {
            Some(h) if BOARD_TEXTS.contains(&h) => f(None, l),
            Some("footprint" | "module") => {
                let reference = l
                    .children("property")
                    .find(|p| p.arg(0).is_some_and(|a| a.text() == "Reference"))
                    .and_then(|p| p.arg(1))
                    .or_else(|| {
                        l.children("fp_text")
                            .find(|t| t.arg(0).is_some_and(|a| a.raw == "reference"))
                            .and_then(|t| t.arg(1))
                    })
                    .map(Atom::text)
                    .unwrap_or_default();
                for c in l.items.iter_mut().skip(1) {
                    let Some(t) = c.as_list_mut() else {
                        continue;
                    };
                    let is_ref = t.head() == Some("fp_text")
                        && t.arg(0).is_some_and(|a| a.raw == "reference");
                    if t.head().is_some_and(|h| FOOTPRINT_TEXTS.contains(&h)) && !is_ref {
                        f(Some(&reference), t);
                    }
                }
            }
            _ => {}
        }
    }
}

impl Board {
    /// The texts on the board and in its footprints, in file order.
    pub fn texts(&self) -> Vec<TextItem> {
        let mut doc = self.doc.clone();
        let version = self.version;
        let mut out = Vec::new();
        for_each_text(&mut doc, &mut |fp, l| {
            if let Some(i) = text_arg(l) {
                out.push(TextItem {
                    uuid: list_uuid(l),
                    footprint: fp.map(String::from),
                    kind: match (l.head(), l.arg(0)) {
                        (Some("fp_text"), Some(a)) => format!("fp_text {}", a.raw),
                        (h, _) => h.unwrap_or_default().to_string(),
                    },
                    layer: l
                        .child("layer")
                        .and_then(|x| x.arg(0))
                        .map(Atom::text)
                        .unwrap_or_default(),
                    text: shown_text(version, l, i),
                });
            }
        });
        out
    }

    /// Change the text of the board or footprint text with this uuid.
    pub fn set_text(&mut self, uuid: &str, text: &str) -> Result<()> {
        self.commit()?;
        let mut doc = self.doc.clone();
        let mut found = 0;
        for_each_text(&mut doc, &mut |_, l| {
            if list_uuid(l).as_deref() == Some(uuid) {
                if let Some(i) = text_arg(l) {
                    set_arg(l, i, Atom::string(text));
                    found += 1;
                }
            }
        });
        match found {
            0 => Err(err(format!("no text with uuid {uuid:?}"))),
            1 => self.reload(doc),
            _ => Err(err(format!("more than one text has uuid {uuid:?}"))),
        }
    }

    /// Change every board and footprint text that reads exactly `old` (as [`TextItem::text`] shows it) to `new`.
    /// Returns how many changed.
    pub fn replace_text(&mut self, old: &str, new: &str) -> Result<usize> {
        self.commit()?;
        let version = self.version;
        let mut doc = self.doc.clone();
        let mut found = 0;
        for_each_text(&mut doc, &mut |_, l| {
            if let Some(i) = text_arg(l) {
                if shown_text(version, l, i) == old {
                    set_arg(l, i, Atom::string(new));
                    found += 1;
                }
            }
        });
        if found > 0 {
            self.reload(doc)?;
        }
        Ok(found)
    }
}

/// A text as KiCad shows it after loading.
fn shown_text(version: Option<i64>, l: &List, i: usize) -> String {
    let raw = l.arg(i).map(Atom::text).unwrap_or_default();
    let raw = if l.head().is_some_and(|h| h == "gr_text" || h == "fp_text") {
        legacy_text_vars(&raw)
    } else {
        raw
    };
    legacy_overbar(version, raw)
}

/// Set or add one field of the footprint at root item `n`.
fn set_field(
    doc: &mut Document,
    n: usize,
    key: &str,
    value: &str,
    fields: bool,
    hide_list: bool,
) -> Result<()> {
    let root = doc.root_mut().ok_or_else(|| err("no top-level list"))?;
    let parent_indent = root.child_indent().unwrap_or("").to_string();
    let fp = root.items[n]
        .as_list_mut()
        .ok_or_else(|| err("footprint node is not a list"))?;
    let at = |fp: &List, head: &str, pred: &dyn Fn(&List) -> bool| {
        fp.items.iter().position(|n| {
            n.as_list()
                .is_some_and(|l| l.head() == Some(head) && pred(l))
        })
    };
    let legacy_key = match key {
        "Reference" => Some("reference"),
        "Value" => Some("value"),
        _ => None,
    };
    if let Some(j) = at(fp, "property", &|l| {
        l.arg(0).is_some_and(|a| a.text() == key)
    }) {
        set_arg(fp.items[j].as_list_mut().unwrap(), 1, Atom::string(value));
    } else if let Some(j) =
        legacy_key.and_then(|lk| at(fp, "fp_text", &|l| l.arg(0).is_some_and(|a| a.raw == lk)))
    {
        set_arg(fp.items[j].as_list_mut().unwrap(), 1, Atom::string(value));
    } else {
        let node = if fields {
            new_field(fp, key, value, hide_list)
        } else {
            Node::list("property", vec![Atom::string(key), Atom::string(value)])
        };
        let after = fp
            .items
            .iter()
            .rposition(|n| n.head() == Some("property"))
            .or_else(|| {
                // Before the first of these, as KiCad orders a footprint.
                fp.items
                    .iter()
                    .position(|n| {
                        matches!(
                            n.head(),
                            Some("path" | "sheetname" | "sheetfile" | "attr" | "fp_text")
                        )
                    })
                    .map(|p| p - 1)
            })
            .unwrap_or(fp.items.len() - 1);
        fp.insert_child(after + 1, node, &parent_indent);
    }
    Ok(())
}

/// The project as KiCad writes it: two-space indentation, keys in order (serde_json's map is sorted, as is
/// KiCad's), and a final newline.
fn project_json(v: &serde_json::Value) -> Result<String> {
    let mut s = serde_json::to_string_pretty(v).map_err(|e| err(e.to_string()))?;
    s.push('\n');
    Ok(s)
}

/// Replace argument `i` of a list, keeping the whitespace in front of it.
fn set_arg(l: &mut List, i: usize, a: Atom) {
    if let Some(n) = l.items.get_mut(i + 1) {
        n.kind = Kind::Atom(a);
    }
}

/// Rename a net in every `(net ...)`, `(net_name ...)` and `(add_net ...)` below `n`.
fn rename_in(n: &mut Node, is_old: &dyn Fn(&str) -> bool, new: &str, count: &mut usize) {
    let Kind::List(l) = &mut n.kind else {
        return;
    };
    let name_at = match l.head() {
        // `(net "name")` (KiCad 10) or `(net code "name")` (the net table and pads before it).
        Some("net") => match (l.arg(0), l.arg(1)) {
            (_, Some(_)) => Some(1),
            (Some(a), None) if a.as_i64().is_none() || a.is_quoted() => Some(0),
            _ => None,
        },
        Some("net_name" | "add_net") => Some(0),
        _ => None,
    };
    if let Some(i) = name_at {
        if l.arg(i).is_some_and(|a| is_old(&a.text())) {
            set_arg(l, i, Atom::string(new));
            *count += 1;
        }
        return;
    }
    for c in l.items.iter_mut().skip(1) {
        rename_in(c, is_old, new, count);
    }
}

/// A new KiCad 8+ field: a copy of the footprint's Value field (same layer, size and style) with a new name,
/// value and uuid, hidden.
fn new_field(fp: &List, key: &str, value: &str, hide_list: bool) -> Node {
    let base = fp.items.iter().find(|n| {
        n.as_list().is_some_and(|l| {
            l.head() == Some("property") && l.arg(0).is_some_and(|a| a.text() == "Value")
        })
    });
    let mut node = match base {
        Some(b) => b.clone(),
        None => {
            let layer = match fp.child("layer").and_then(|l| l.arg(0)).map(Atom::text) {
                Some(l) if l == "B.Cu" => "B.Fab",
                _ => "F.Fab",
            };
            let mut n = Node::list("property", vec![Atom::string(key), Atom::string(value)]);
            let l = n.as_list_mut().unwrap();
            for c in [
                Node::list(
                    "at",
                    vec![Atom::symbol("0"), Atom::symbol("0"), Atom::symbol("0")],
                ),
                Node::list("layer", vec![Atom::string(layer)]),
                Node::list("uuid", vec![Atom::string("")]),
                {
                    let mut e = Node::list("effects", vec![]);
                    let mut font = Node::list("font", vec![]);
                    font.as_list_mut().unwrap().items.extend([
                        Node {
                            pre: " ".into(),
                            ..Node::list("size", vec![Atom::symbol("1"), Atom::symbol("1")])
                        },
                        Node {
                            pre: " ".into(),
                            ..Node::list("thickness", vec![Atom::symbol("0.15")])
                        },
                    ]);
                    font.pre = " ".into();
                    e.as_list_mut().unwrap().items.push(font);
                    e
                },
            ] {
                l.items.push(Node {
                    pre: " ".into(),
                    ..c
                });
            }
            n
        }
    };
    let l = node.as_list_mut().unwrap();
    set_arg(l, 0, Atom::string(key));
    set_arg(l, 1, Atom::string(value));
    // A fresh uuid.
    let id = if l.child("uuid").is_some() {
        "uuid"
    } else {
        "tstamp"
    };
    if let Some(u) = l.child_mut(id) {
        set_arg(u, 0, Atom::string(&crate::writer::new_uuid()));
    }
    // Hidden, in the file's style: drop what is there, then add it before the uuid.
    l.items.retain(|n| {
        !(n.head() == Some("hide")
            || n.as_atom()
                .is_some_and(|a| !a.is_quoted() && a.raw == "hide"))
    });
    let hide = if hide_list {
        Node::list("hide", vec![Atom::symbol("yes")])
    } else {
        Node::atom("", Atom::symbol("hide"))
    };
    let pos = l
        .items
        .iter()
        .position(|n| matches!(n.head(), Some("uuid" | "tstamp" | "effects")))
        .unwrap_or(l.items.len());
    // Same line break as the item it goes before.
    let pre = l.items.get(pos).map_or(" ".into(), |n| n.pre.clone());
    l.items.insert(pos, Node { pre, ..hide });
    node
}
