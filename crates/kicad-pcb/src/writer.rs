//! The writer. Model edits go back into the lossless tree; everything not edited keeps its bytes.
//!
//! The model's objects remember their node (`node`: the index in the root list). To write, the writer builds a
//! fresh model of the stored tree, compares it with the edited model, and then:
//!
//! - patches the nodes of changed objects in place (only the fields that changed);
//! - removes the nodes of objects the model no longer holds;
//! - adds new tracks, arcs and vias (`node: None`) in the file's own style, each with a new uuid when it has
//!   none, after the last node of their kind.
//!
//! Supported edits: moving a footprint (its own zones move with it; rotation is refused for now, since KiCad
//! keeps pad, text and property angles absolute); track, arc and via geometry, width, size, drill, layers and
//! net; deleting footprints, tracks, arcs, vias, zones and drawings (a deleted via or track must lose its
//! teardrop zones too: `Board::remove_via`, `Board::remove_track`); adding tracks, arcs and vias, whose uuids must be new. Any other change is refused with
//! [`Error::Model`], so a write never silently drops an edit.

use crate::model::{self, Board, Footprint, Track, TrackArc, Via};
use crate::sexpr::{self, Atom, Document, List, Node};
use crate::{Error, Result};
use std::collections::BTreeMap;

fn err(msg: impl Into<String>) -> Error {
    Error::Model(msg.into())
}

/// Extra entropy for [`new_uuid`], from [`seed_uuids`].
static UUID_SEED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Mix `seed` into the uuids [`new_uuid`] makes. Needed only where the clock and process id are not available
/// (wasm32-unknown-unknown: pass a value from `crypto.getRandomValues`); elsewhere it adds to them.
pub fn seed_uuids(seed: u64) {
    UUID_SEED.fetch_xor(seed, std::sync::atomic::Ordering::Relaxed);
}

/// A new random (version 4) uuid, in KiCad's lower-case form.
pub fn new_uuid() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    // wasm32-unknown-unknown has no clock or process id (both panic there).
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
        ^ ((std::process::id() as u64) << 32);
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    let t = 0x5EED_u64;
    let mut s = t
        ^ UUID_SEED.load(Ordering::Relaxed)
        ^ COUNTER
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let mut next = || {
        // splitmix64
        s = s.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    };
    let (a, b) = (next(), next());
    let b = (b & 0x3FFF_FFFF_FFFF_FFFF) | 0x8000_0000_0000_0000; // variant 10
    let a = (a & 0xFFFF_FFFF_FFFF_0FFF) | 0x0000_0000_0000_4000; // version 4
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        a >> 32,
        (a >> 16) & 0xFFFF,
        a & 0xFFFF,
        b >> 48,
        b & 0xFFFF_FFFF_FFFF
    )
}

/// The board as `.kicad_pcb` text, with the model's edits applied.
pub fn to_text(board: &Board) -> Result<String> {
    Ok(apply(board)?.print())
}

/// How the file writes what the writer adds.
struct Style {
    /// KiCad 8 (format 20231212) and later: one field per line, `(uuid ...)`; before: one line, `(tstamp ...)`.
    multiline: bool,
    /// KiCad 10: `(net "name")`; before: `(net code)` with a net table.
    net_names: bool,
    /// Net name → code, for files with a net table.
    codes: BTreeMap<String, i64>,
}

impl Style {
    fn net_atom(&self, net: &Option<String>) -> Result<Option<Atom>> {
        match net {
            None if self.net_names => Ok(None),
            None => Ok(Some(Atom::symbol("0"))),
            Some(n) if self.net_names => Ok(Some(Atom::string(n))),
            Some(n) => match self.codes.get(n) {
                Some(c) => Ok(Some(Atom::symbol(c.to_string()))),
                None => Err(err(format!("net {n:?} is not in the board's net table"))),
            },
        }
    }
}

pub(crate) fn apply(b: &Board) -> Result<Document> {
    let orig = Board::from_doc(b.doc.clone(), &b.file_name, b.project.as_deref())?;
    let style = Style {
        multiline: b.version.unwrap_or(0) >= 20231212,
        net_names: orig.net_codes.is_empty(),
        codes: orig
            .net_codes
            .iter()
            .map(|(c, n)| (n.clone(), *c))
            .collect(),
    };
    let mut doc = b.doc.clone();
    let root = doc.root_mut().ok_or_else(|| err("no top-level list"))?;
    let mut removed: Vec<usize> = Vec::new();

    // Footprints.
    let by_node: BTreeMap<usize, &Footprint> = orig
        .footprints
        .iter()
        .filter_map(|f| f.node.map(|n| (n, f)))
        .collect();
    let kept: Vec<usize> = b.footprints.iter().filter_map(|f| f.node).collect();
    if kept.len() != kept.iter().collect::<std::collections::BTreeSet<_>>().len() {
        return Err(err("two footprints share a node"));
    }
    check_new_uuids(&orig, b)?;
    for f in &b.footprints {
        let Some(n) = f.node else {
            return Err(err(format!(
                "adding footprints is not supported ({})",
                f.reference
            )));
        };
        let o = by_node.get(&n).ok_or_else(|| {
            err(format!(
                "footprint {}: node {n} is not a footprint",
                f.reference
            ))
        })?;
        if f != *o {
            patch_footprint(list_at(root, n)?, o, f)?;
        }
    }
    removed.extend(by_node.keys().filter(|n| !kept.contains(n)));

    // Tracks, arcs, vias.
    let mut added: Vec<Node> = Vec::new();
    sync_kind(
        &orig.tracks,
        &b.tracks,
        |t| t.node,
        root,
        &mut removed,
        |l, o, t| patch_track(l, o, t, &style),
    )?;
    sync_kind(
        &orig.arcs,
        &b.arcs,
        |t| t.node,
        root,
        &mut removed,
        |l, o, t| patch_arc(l, o, t, &style),
    )?;
    sync_kind(
        &orig.vias,
        &b.vias,
        |t| t.node,
        root,
        &mut removed,
        |l, o, t| patch_via(l, o, t, &style),
    )?;
    // A deleted via or track must take its teardrops (KiCad 8+ zones with `(attr (teardrop ...))`) with it, or a
    // copper fill stays where it was: refuse a model that keeps them (`Board::remove_via`/`remove_track` do not).
    let gone = |n: &Option<usize>| n.is_some_and(|n| removed.contains(&n));
    let mut spots: Vec<([i64; 2], i64)> = Vec::new();
    spots.extend(
        orig.vias
            .iter()
            .filter(|v| gone(&v.node))
            .map(|v| (v.position, v.diameter / 2)),
    );
    for t in orig.tracks.iter().filter(|t| gone(&t.node)) {
        spots.extend([(t.start, t.width / 2), (t.end, t.width / 2)]);
    }
    for t in orig.arcs.iter().filter(|t| gone(&t.node)) {
        spots.extend([(t.start, t.width / 2), (t.end, t.width / 2)]);
    }
    let kept_zones: Vec<usize> = b.zones.iter().filter_map(|z| z.node).collect();
    for z in orig.zones.iter().filter(|z| z.teardrop) {
        let Some(n) = z.node else { continue };
        if kept_zones.contains(&n) && spots.iter().any(|(p, r)| model::zone_touches(z, *p, *r)) {
            return Err(err(format!(
                "a deleted via or track keeps its teardrop zone {:?}; delete it too (Board::remove_via, remove_track)",
                z.uuid
            )));
        }
    }
    for t in b.tracks.iter().filter(|t| t.node.is_none()) {
        added.push(new_track(t, &style)?);
    }
    for t in b.arcs.iter().filter(|t| t.node.is_none()) {
        added.push(new_arc(t, &style)?);
    }
    for v in b.vias.iter().filter(|v| v.node.is_none()) {
        added.push(new_via(v, &style)?);
    }

    // Zones and drawings: deletion only.
    sync_kind(
        &orig.zones,
        &b.zones,
        |z| z.node,
        root,
        &mut removed,
        |_, _, z| {
            Err(err(format!(
                "editing zones is not supported (zone {:?})",
                z.uuid
            )))
        },
    )?;
    sync_kind(
        &orig.graphics,
        &b.graphics,
        |g| g.node,
        root,
        &mut removed,
        |_, _, g| {
            Err(err(format!(
                "editing board drawings is not supported ({} {:?})",
                g.head, g.uuid
            )))
        },
    )?;
    if b.zones.iter().any(|z| z.node.is_none()) || b.graphics.iter().any(|g| g.node.is_none()) {
        return Err(err("adding zones or drawings is not supported"));
    }

    removed.sort_unstable();
    removed.dedup();
    // KiCad drops a deleted item from the groups and generated items (tuning patterns) that list it, so a
    // member uuid never points at nothing.
    // An 8-digit legacy timestamp may be listed in its padded uuid form, as the model reads it.
    let id_forms = |t: String| {
        let t = t.to_ascii_lowercase();
        let padded = (t.len() == 8 && t.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| format!("00000000-0000-0000-0000-0000{t}"));
        std::iter::once(t).chain(padded)
    };
    let gone_ids: std::collections::BTreeSet<String> = removed
        .iter()
        .filter_map(|&i| root.items.get(i)?.as_list())
        .filter_map(|l| l.child("uuid").or_else(|| l.child("tstamp"))?.arg(0))
        .flat_map(|a| id_forms(a.text()))
        .collect();
    if !gone_ids.is_empty() {
        let mut emptied = Vec::new();
        for (i, n) in root.items.iter_mut().enumerate() {
            let Some(members) = n
                .as_list_mut()
                .filter(|l| matches!(l.head(), Some("group" | "generated")))
                .and_then(|l| l.child_mut("members"))
            else {
                continue;
            };
            let before = members.items.len();
            // items[0] is the head symbol `members`.
            let mut k = 0;
            members.items.retain(|a| {
                k += 1;
                k == 1
                    || a.as_atom()
                        .is_none_or(|x| !gone_ids.contains(&x.text().to_ascii_lowercase()))
            });
            // A group or tuning pattern whose every member was deleted goes too.
            if members.items.len() == 1 && before > 1 {
                emptied.push(i);
            }
        }
        removed.extend(emptied);
        removed.sort_unstable();
        removed.dedup();
    }
    for i in removed.into_iter().rev() {
        root.items.remove(i);
    }
    if !added.is_empty() {
        // After the last track, arc or via; else at the end.
        let at = root
            .items
            .iter()
            .rposition(|n| matches!(n.head(), Some("segment" | "arc" | "via")))
            .map_or(root.items.len(), |i| i + 1);
        for (k, node) in added.into_iter().enumerate() {
            root.insert_child(at + k, node, "");
        }
    }
    Ok(doc)
}

/// New objects must not reuse a uuid the board already has, nor share one between them.
fn check_new_uuids(orig: &Board, b: &Board) -> Result<()> {
    let mut seen: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
    let fps = orig.footprints.iter().flat_map(|f| {
        std::iter::once(&f.uuid)
            .chain(f.pads.iter().map(|p| &p.uuid))
            .chain(f.graphics.iter().map(|g| &g.uuid))
    });
    let others = orig
        .tracks
        .iter()
        .map(|t| &t.uuid)
        .chain(orig.arcs.iter().map(|t| &t.uuid))
        .chain(orig.vias.iter().map(|t| &t.uuid))
        .chain(orig.zones.iter().map(|t| &t.uuid))
        .chain(orig.graphics.iter().map(|t| &t.uuid));
    seen.extend(fps.chain(others).flatten().map(String::as_str));
    let new = b
        .tracks
        .iter()
        .filter(|t| t.node.is_none())
        .map(|t| &t.uuid)
        .chain(b.arcs.iter().filter(|t| t.node.is_none()).map(|t| &t.uuid))
        .chain(b.vias.iter().filter(|t| t.node.is_none()).map(|t| &t.uuid));
    for u in new.flatten() {
        if !seen.insert(u.as_str()) {
            return Err(err(format!("a new object reuses uuid {u}")));
        }
    }
    Ok(())
}

fn list_at(root: &mut List, i: usize) -> Result<&mut List> {
    root.items
        .get_mut(i)
        .and_then(Node::as_list_mut)
        .ok_or_else(|| err(format!("node {i} is not a list")))
}

/// Patch changed objects of one kind and note the nodes of removed ones. New objects (`node: None`) are left
/// to the caller.
fn sync_kind<T: PartialEq>(
    orig: &[T],
    new: &[T],
    node: impl Fn(&T) -> Option<usize>,
    root: &mut List,
    removed: &mut Vec<usize>,
    patch: impl Fn(&mut List, &T, &T) -> Result<()>,
) -> Result<()> {
    let by_node: BTreeMap<usize, &T> = orig
        .iter()
        .filter_map(|t| node(t).map(|n| (n, t)))
        .collect();
    let mut kept = std::collections::BTreeSet::new();
    for t in new {
        let Some(n) = node(t) else { continue };
        let o = by_node
            .get(&n)
            .ok_or_else(|| err(format!("node {n} does not hold an object of this kind")))?;
        if !kept.insert(n) {
            return Err(err(format!("two objects share node {n}")));
        }
        if t != *o {
            patch(list_at(root, n)?, o, t)?;
        }
    }
    removed.extend(by_node.keys().filter(|n| !kept.contains(n)));
    Ok(())
}

// ---------------------------------------------------------------- patching fields

/// Replace the leading atom arguments of the child `head` with `atoms`, keeping their spacing.
fn set_args(l: &mut List, head: &str, atoms: Vec<Atom>) -> Result<()> {
    let c = l
        .child_mut(head)
        .ok_or_else(|| err(format!("missing ({head})")))?;
    set_args_here(c, atoms);
    Ok(())
}

fn point(p: [i64; 2]) -> Vec<Atom> {
    vec![Atom::mm(p[0]), Atom::mm(p[1])]
}

/// `(at x y [angle])`, the angle left out when it is 0, as KiCad writes it.
fn at_atoms(p: [i64; 2], deg: f64) -> Vec<Atom> {
    let mut v = point(p);
    if deg != 0.0 {
        v.push(Atom::number(deg));
    }
    v
}

fn set_net(l: &mut List, net: &Option<String>, style: &Style) -> Result<()> {
    match (style.net_atom(net)?, l.child("net").is_some()) {
        (Some(a), true) => set_args(l, "net", vec![a]),
        (Some(a), false) => {
            l.push_child(Node::list("net", vec![a]), "");
            Ok(())
        }
        (None, true) => {
            l.items.retain(|n| n.head() != Some("net"));
            Ok(())
        }
        (None, false) => Ok(()),
    }
}

/// The track's copper layer: `(layer "F.Cu")`, or the first name of `(layers ...)`.
fn set_layer(l: &mut List, layer: &str) -> Result<()> {
    if l.child("layer").is_some() {
        return set_args(l, "layer", vec![Atom::string(layer)]);
    }
    // KiCad 10 `(layers "F.Cu" "F.Mask")`: a track with a solder mask opening; the mask follows the side.
    let c = l
        .child_mut("layers")
        .ok_or_else(|| err("missing (layer)"))?;
    let names: Vec<String> = c
        .args()
        .iter()
        .filter_map(|n| n.as_atom())
        .map(Atom::text)
        .collect();
    let mut atoms = vec![Atom::string(layer)];
    for extra in names.iter().skip(1) {
        let mask = match layer {
            "F.Cu" if extra.ends_with(".Mask") => "F.Mask",
            "B.Cu" if extra.ends_with(".Mask") => "B.Mask",
            _ if extra.ends_with(".Mask") => {
                return Err(err(format!(
                    "a track with a mask opening cannot move to {layer}"
                )))
            }
            _ => extra.as_str(),
        };
        atoms.push(Atom::string(mask));
    }
    set_args_here(c, atoms);
    Ok(())
}

fn unsupported<T: std::fmt::Debug>(what: &str, a: &T, b: &T) -> Error {
    err(format!("unsupported edit of {what}: {a:?} -> {b:?}"))
}

fn patch_track(l: &mut List, o: &Track, t: &Track, style: &Style) -> Result<()> {
    if (&o.uuid, o.locked) != (&t.uuid, t.locked) {
        return Err(unsupported(
            "a track's uuid or lock",
            &(&o.uuid, o.locked),
            &(&t.uuid, t.locked),
        ));
    }
    if o.start != t.start {
        set_args(l, "start", point(t.start))?;
    }
    if o.end != t.end {
        set_args(l, "end", point(t.end))?;
    }
    if o.width != t.width {
        set_args(l, "width", vec![Atom::mm(t.width)])?;
    }
    if o.layer != t.layer {
        set_layer(l, &t.layer)?;
    }
    if o.net != t.net {
        set_net(l, &t.net, style)?;
    }
    Ok(())
}

fn patch_arc(l: &mut List, o: &TrackArc, t: &TrackArc, style: &Style) -> Result<()> {
    if (&o.uuid, o.locked) != (&t.uuid, t.locked) {
        return Err(unsupported(
            "an arc's uuid or lock",
            &(&o.uuid, o.locked),
            &(&t.uuid, t.locked),
        ));
    }
    for (head, a, b) in [
        ("start", o.start, t.start),
        ("mid", o.mid, t.mid),
        ("end", o.end, t.end),
    ] {
        if a != b {
            set_args(l, head, point(b))?;
        }
    }
    if o.width != t.width {
        set_args(l, "width", vec![Atom::mm(t.width)])?;
    }
    if o.layer != t.layer {
        set_layer(l, &t.layer)?;
    }
    if o.net != t.net {
        set_net(l, &t.net, style)?;
    }
    Ok(())
}

fn patch_via(l: &mut List, o: &Via, v: &Via, style: &Style) -> Result<()> {
    if (&o.uuid, o.locked, o.kind) != (&v.uuid, v.locked, v.kind) {
        return Err(unsupported(
            "a via's uuid, lock or kind",
            &(&o.uuid, o.locked, o.kind),
            &(&v.uuid, v.locked, v.kind),
        ));
    }
    if o.position != v.position {
        set_args(l, "at", point(v.position))?;
    }
    if o.diameter != v.diameter {
        set_args(l, "size", vec![Atom::mm(v.diameter)])?;
    }
    if o.drill != v.drill {
        if l.child("drill").is_some() {
            set_args(l, "drill", vec![Atom::mm(v.drill)])?;
        } else {
            l.push_child(Node::list("drill", vec![Atom::mm(v.drill)]), "");
        }
    }
    if o.layers != v.layers {
        set_args(
            l,
            "layers",
            v.layers.iter().map(|s| Atom::string(s)).collect(),
        )?;
    }
    if o.net != v.net {
        set_net(l, &v.net, style)?;
    }
    Ok(())
}

fn patch_footprint(l: &mut List, o: &Footprint, f: &Footprint) -> Result<()> {
    // Rotation is refused: KiCad stores pad, text and property angles absolute and a footprint's zones in board
    // coordinates, and the model holds pad angles absolute too; rotating needs all of them turned together.
    let mut same = f.clone();
    same.position = o.position;
    if same != *o {
        return Err(err(format!(
            "footprint {}: only moving a footprint is supported (no rotation, no other change)",
            f.reference
        )));
    }
    if l.child("at").is_none() {
        return Err(err(format!(
            "footprint {}: (transform) placement is not supported",
            f.reference
        )));
    }
    set_args(l, "at", at_atoms(f.position, f.rotation))?;
    // Zones inside a footprint (keepouts) are stored in board coordinates: they move with it.
    let d = [f.position[0] - o.position[0], f.position[1] - o.position[1]];
    for n in l.items.iter_mut().skip(1) {
        if let Some(z) = n.as_list_mut().filter(|z| z.head() == Some("zone")) {
            shift_points(z, d)?;
        }
    }
    Ok(())
}

/// Move every point under `(polygon)` and `(filled_polygon)` of a zone by `d`.
fn shift_points(zone: &mut List, d: [i64; 2]) -> Result<()> {
    fn shift(l: &mut List, d: [i64; 2]) -> Result<()> {
        let x = l.arg(0).and_then(Atom::as_nm);
        let y = l.arg(1).and_then(Atom::as_nm);
        let (Some(x), Some(y)) = (x, y) else {
            return Err(err("zone point without coordinates"));
        };
        set_args_here(l, point([x + d[0], y + d[1]]));
        Ok(())
    }
    for n in zone.items.iter_mut().skip(1) {
        let Some(p) = n.as_list_mut() else { continue };
        if !matches!(p.head(), Some("polygon" | "filled_polygon")) {
            continue;
        }
        let Some(pts) = p.child_mut("pts") else {
            continue;
        };
        for q in pts.items.iter_mut().skip(1) {
            let Some(q) = q.as_list_mut() else { continue };
            match q.head() {
                Some("xy") => shift(q, d)?,
                Some("arc") => {
                    for k in q.items.iter_mut().skip(1) {
                        if let Some(k) = k.as_list_mut() {
                            shift(k, d)?;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// Replace this list's own leading atom arguments.
fn set_args_here(c: &mut List, atoms: Vec<Atom>) {
    let old = c.items[1..]
        .iter()
        .take_while(|n| n.as_atom().is_some())
        .count();
    let pres: Vec<crate::sexpr::Str> = c.items[1..1 + old].iter().map(|n| n.pre.clone()).collect();
    let nodes: Vec<Node> = atoms
        .into_iter()
        .enumerate()
        .map(|(i, a)| Node::atom(pres.get(i).cloned().unwrap_or_else(|| " ".into()), a))
        .collect();
    c.items.splice(1..1 + old, nodes);
}

// ---------------------------------------------------------------- new objects

/// Build a node from KiCad-style text: one field per line (KiCad 8+) or one line.
fn build(head: &str, fields: Vec<String>, style: &Style) -> Result<Node> {
    let text = if style.multiline {
        format!(
            "({head}\n{}\n)",
            fields
                .iter()
                .map(|f| format!("\t{f}"))
                .collect::<Vec<_>>()
                .join("\n")
        )
    } else {
        format!("({head} {})", fields.join(" "))
    };
    let mut doc = sexpr::parse(&text).map_err(|e| err(format!("internal: {}", e.message)))?;
    doc.nodes.pop().ok_or_else(|| err("internal: empty node"))
}

fn raw(head: &str, atoms: Vec<Atom>) -> String {
    let mut s = format!("({head}");
    for a in atoms {
        s.push(' ');
        s.push_str(&a.raw);
    }
    s.push(')');
    s
}

fn tail(net: &Option<String>, uuid: &Option<String>, style: &Style) -> Result<Vec<String>> {
    let mut v = Vec::new();
    if let Some(a) = style.net_atom(net)? {
        v.push(raw("net", vec![a]));
    }
    let id = uuid.clone().unwrap_or_else(new_uuid);
    v.push(if style.multiline {
        raw("uuid", vec![Atom::string(&id)])
    } else {
        raw("tstamp", vec![Atom::symbol(id)])
    });
    Ok(v)
}

fn new_track(t: &Track, style: &Style) -> Result<Node> {
    let mut f = vec![
        raw("start", point(t.start)),
        raw("end", point(t.end)),
        raw("width", vec![Atom::mm(t.width)]),
    ];
    if t.locked {
        f.push(raw("locked", vec![Atom::symbol("yes")]));
    }
    f.push(raw("layer", vec![Atom::string(&t.layer)]));
    f.extend(tail(&t.net, &t.uuid, style)?);
    build("segment", f, style)
}

fn new_arc(t: &TrackArc, style: &Style) -> Result<Node> {
    let mut f = vec![
        raw("start", point(t.start)),
        raw("mid", point(t.mid)),
        raw("end", point(t.end)),
        raw("width", vec![Atom::mm(t.width)]),
    ];
    if t.locked {
        f.push(raw("locked", vec![Atom::symbol("yes")]));
    }
    f.push(raw("layer", vec![Atom::string(&t.layer)]));
    f.extend(tail(&t.net, &t.uuid, style)?);
    build("arc", f, style)
}

fn new_via(v: &Via, style: &Style) -> Result<Node> {
    let mut f = Vec::new();
    // KiCad 10.0 reads the via type as a bare flag after the head, `(via blind ...)` / `(via micro ...)`;
    // it refuses `(type blind)` ("Expecting blind, micro, at, ... Got 'type'").
    let head = match v.kind {
        crate::dump::ViaKind::Through => "via",
        crate::dump::ViaKind::BlindBuried => "via blind",
        crate::dump::ViaKind::Micro => "via micro",
    };
    if v.locked {
        f.push(raw("locked", vec![Atom::symbol("yes")]));
    }
    f.extend([
        raw("at", point(v.position)),
        raw("size", vec![Atom::mm(v.diameter)]),
        raw("drill", vec![Atom::mm(v.drill)]),
        raw("layers", v.layers.iter().map(|s| Atom::string(s)).collect()),
    ]);
    f.extend(tail(&v.net, &v.uuid, style)?);
    build(head, f, style)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuids_are_version_4_and_differ() {
        let (a, b) = (new_uuid(), new_uuid());
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        assert_eq!(&a[14..15], "4");
        assert!(matches!(&a[19..20], "8" | "9" | "a" | "b"));
    }

    fn tiny() -> Board {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/tiny.kicad_pcb"
        ))
        .unwrap();
        crate::read_board_str(&text, "tiny.kicad_pcb", None).unwrap()
    }

    #[test]
    fn new_blind_and_micro_vias_use_the_flag_kicad_reads() {
        for (kind, flag) in [
            (crate::dump::ViaKind::BlindBuried, "blind"),
            (crate::dump::ViaKind::Micro, "micro"),
        ] {
            let mut b = tiny();
            let mut v = b.vias[0].clone();
            v.node = None;
            v.uuid = None;
            v.kind = kind;
            v.position = [12_000_000, 3_000_000];
            b.vias.push(v);
            let text = to_text(&b).unwrap();
            assert!(text.contains(&format!("(via {flag}")), "{flag}: {text}");
            assert!(
                !text.contains(&format!("(type {flag})")),
                "{flag}: written as (type {flag})"
            );
            let back = crate::read_board_str(&text, "tiny.kicad_pcb", None).unwrap();
            assert!(back.vias.iter().any(|v| v.kind == kind));
        }
    }

    #[test]
    fn rotation_is_refused() {
        let mut b = tiny();
        b.footprints[0].rotation += 90.0;
        assert!(to_text(&b).is_err());
    }

    #[test]
    fn a_reused_uuid_is_refused() {
        let mut b = tiny();
        let mut t = b.tracks[0].clone();
        t.node = None;
        b.tracks.push(t);
        assert!(to_text(&b).is_err());
    }

    #[test]
    fn two_footprints_on_one_node_are_refused() {
        let mut b = tiny();
        let f = b.footprints[0].clone();
        b.footprints.push(f);
        assert!(to_text(&b).is_err());
    }

    #[test]
    fn a_moved_track_with_a_mask_opening_keeps_the_mask_on_its_side() {
        let mut l = match crate::sexpr::parse(
            "(segment (start 0 0) (end 1 0) (width 0.2) (layers \"F.Cu\" \"F.Mask\"))",
        )
        .unwrap()
        .nodes
        .remove(0)
        .kind
        {
            crate::sexpr::Kind::List(l) => l,
            _ => unreachable!(),
        };
        set_layer(&mut l, "B.Cu").unwrap();
        let names: Vec<String> = l
            .child("layers")
            .unwrap()
            .args()
            .iter()
            .filter_map(|n| n.as_atom())
            .map(Atom::text)
            .collect();
        assert_eq!(names, ["B.Cu", "B.Mask"]);
        assert!(set_layer(&mut l, "In1.Cu").is_err());
    }

    #[test]
    fn unchanged_board_writes_its_own_bytes() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/tiny.kicad_pcb"
        ))
        .unwrap();
        let b = crate::read_board_str(&text, "tiny.kicad_pcb", None).unwrap();
        assert_eq!(to_text(&b).unwrap(), text);
    }
}
