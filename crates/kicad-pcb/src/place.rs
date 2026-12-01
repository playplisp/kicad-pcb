//! Footprint placement edits on the stored tree: rotate a footprint, flip it to the other side.
//!
//! Like the edits in `edit`, each one writes the model's pending edits into the tree first, then changes the
//! footprint's list, then reads the board again. They follow what KiCad 10 writes after `FOOTPRINT::Rotate`
//! and `FOOTPRINT::Flip` (left-right, KiCad's default): checked by `tests/kicad/check_place.py`, which makes
//! KiCad do the same edits and compares KiCad's dumps of both files.

use crate::geom;
use crate::model::Board;
use crate::sexpr::{Atom, List};
use crate::{Error, Result};

fn err(msg: impl Into<String>) -> Error {
    Error::Model(msg.into())
}

/// An angle in (-180, 180], as KiCad normalises a footprint's.
fn norm180(a: f64) -> f64 {
    let mut a = a.rem_euclid(360.0);
    if a > 180.0 {
        a -= 360.0;
    }
    clean(a)
}

/// An angle in [0, 360), as KiCad normalises a pad's and a text's.
fn norm360(a: f64) -> f64 {
    clean(a.rem_euclid(360.0))
}

/// Round away float noise (KiCad keeps angles to a thousandth of a degree in files).
fn clean(a: f64) -> f64 {
    let r = (a * 1e6).round() / 1e6;
    if r == 360.0 || r == -0.0 {
        0.0
    } else {
        r
    }
}

/// The numbers of argument `i..` of a list.
fn nums(l: &List) -> Vec<f64> {
    l.args()
        .iter()
        .map_while(|n| n.as_atom().and_then(Atom::as_f64))
        .collect()
}

/// Replace a list's leading numbers with `v` (an angle of 0 is left out, as KiCad writes `(at x y)`), keeping
/// what follows them (`unlocked` in old files).
fn set_nums(l: &mut List, v: &[f64], keep_zero_angle: bool) {
    let old = nums(l).len();
    let mut v = v.to_vec();
    if v.len() == 3 && v[2] == 0.0 && !keep_zero_angle {
        v.pop();
    }
    let tail: Vec<_> = l.items.drain(1 + old..).collect();
    l.items.truncate(1);
    for x in v {
        l.items.push(crate::sexpr::Node::atom(" ", Atom::number(x)));
    }
    l.items.extend(tail);
}

/// A point list's coordinates in nm.
fn point_nm(l: &List) -> Option<[i64; 2]> {
    Some([l.arg(0)?.as_nm()?, l.arg(1)?.as_nm()?])
}

fn set_point(l: &mut List, p: [i64; 2]) {
    let rest = nums(l).len().saturating_sub(2);
    let extra: Vec<f64> = nums(l).into_iter().skip(2).take(rest).collect();
    let tail: Vec<_> = l.items.drain(1 + 2 + rest..).collect();
    l.items.truncate(1);
    l.items.push(crate::sexpr::Node::atom(" ", Atom::mm(p[0])));
    l.items.push(crate::sexpr::Node::atom(" ", Atom::mm(p[1])));
    for x in extra {
        l.items.push(crate::sexpr::Node::atom(" ", Atom::number(x)));
    }
    l.items.extend(tail);
}

/// Apply `f` to every point list (`xy`, `start`, `mid`, `end`, `center`) below `l`.
fn for_points(l: &mut List, f: &mut dyn FnMut(&mut List)) {
    for n in l.items.iter_mut().skip(1) {
        let Some(c) = n.as_list_mut() else { continue };
        match c.head() {
            Some("xy" | "start" | "mid" | "end" | "center") if point_nm(c).is_some() => f(c),
            _ => for_points(c, f),
        }
    }
}

/// The footprint lists a text or pad sits in: KiCad stores their angle absolute.
const ANGLED: [&str; 3] = ["pad", "property", "fp_text"];

/// The board-side twin of a layer name (`GetFlippedLayer`): `F.x` and `B.x` swap, inner copper layer `k` of
/// `n` copper layers becomes `n - 1 - k`; wildcards and other layers stay.
fn flipped_layer(s: &str, copper: usize) -> Option<String> {
    if let Some(r) = s.strip_prefix("F.") {
        Some(format!("B.{r}"))
    } else if let Some(r) = s.strip_prefix("B.") {
        Some(format!("F.{r}"))
    } else {
        let k: usize = s.strip_prefix("In")?.strip_suffix(".Cu")?.parse().ok()?;
        (copper > 2 && k < copper - 1).then(|| format!("In{}.Cu", copper - 1 - k))
    }
}

/// Swap sides in every `(layer ..)` and `(layers ..)` below `l`.
fn flip_layers(l: &mut List, copper: usize) {
    for n in l.items.iter_mut().skip(1) {
        let Some(c) = n.as_list_mut() else { continue };
        if matches!(c.head(), Some("layer" | "layers")) {
            for a in c.items.iter_mut().skip(1) {
                let Some(t) = a.as_atom().map(|x| (x.text(), x.is_quoted())) else {
                    continue;
                };
                if let Some(f) = flipped_layer(&t.0, copper) {
                    a.kind = crate::sexpr::Kind::Atom(if t.1 {
                        Atom::string(&f)
                    } else {
                        Atom::symbol(f)
                    });
                }
            }
        }
        flip_layers(c, copper);
    }
}

impl Board {
    /// The footprint's list in the tree, after writing pending model edits.
    fn footprint_node(&mut self, i: usize) -> Result<usize> {
        if i >= self.footprints.len() {
            return Err(err(format!("no footprint {i}")));
        }
        self.commit()?;
        let f = self
            .footprints
            .get(i)
            .ok_or_else(|| err(format!("no footprint {i}")))?;
        f.node.ok_or_else(|| err("footprint not written"))
    }

    /// Rotate footprint `i` by `degrees` (counter-clockwise on screen, as KiCad's rotate) about its own
    /// position: its pads, texts and zones turn with it.
    pub fn rotate_footprint(&mut self, i: usize, degrees: f64) -> Result<()> {
        if !degrees.is_finite() {
            return Err(err(format!("cannot rotate by {degrees} degrees")));
        }
        let n = self.footprint_node(i)?;
        let mut doc = self.doc.clone();
        let fp = doc
            .root_mut()
            .and_then(|r| r.items[n].as_list_mut())
            .ok_or_else(|| err("footprint node not found"))?;
        rotate_list(fp, degrees)?;
        self.reload(doc)
    }

    /// Flip footprint `i` to the other side of the board, as KiCad's flip does (mirrored left to right about
    /// its position): layers swap sides, the footprint's local drawing mirrors, and texts are mirrored.
    pub fn flip_footprint(&mut self, i: usize) -> Result<()> {
        let n = self.footprint_node(i)?;
        let mut doc = self.doc.clone();
        let fp = doc
            .root_mut()
            .and_then(|r| r.items[n].as_list_mut())
            .ok_or_else(|| err("footprint node not found"))?;
        let copper = self
            .layers
            .iter()
            .filter(|l| l.name.ends_with(".Cu"))
            .count();
        flip_list(fp, copper)?;
        self.reload(doc)
    }
}

fn placement(fp: &List) -> Result<(f64, f64, f64)> {
    let at = fp
        .child("at")
        .ok_or_else(|| err("footprint has no (at): (transform) placement is not supported"))?;
    match nums(at).as_slice() {
        [x, y] => Ok((*x, *y, 0.0)),
        [x, y, r, ..] => Ok((*x, *y, *r)),
        _ => Err(err("footprint (at) without coordinates")),
    }
}

/// Rotate a footprint list in place.
pub(crate) fn rotate_list(fp: &mut List, d: f64) -> Result<()> {
    let (x, y, r) = placement(fp)?;
    let pos = [(x * 1e6).round() as i64, (y * 1e6).round() as i64];
    set_nums(fp.child_mut("at").unwrap(), &[x, y, norm180(r + d)], false);
    for c in fp.items.iter_mut().skip(1) {
        let Some(l) = c.as_list_mut() else { continue };
        match l.head() {
            Some(h) if ANGLED.contains(&h) => {
                let is_pad = h == "pad";
                if let Some(at) = l.child_mut("at") {
                    let v = nums(at);
                    if v.len() >= 2 {
                        let a = v.get(2).copied().unwrap_or(0.0);
                        set_nums(at, &[v[0], v[1], norm360(a + d)], false);
                    }
                }
                if !is_pad {
                    keep_upright(l);
                }
            }
            // Zones in a footprint are in board coordinates.
            Some("zone") => for_points(l, &mut |p| {
                let q = point_nm(p).unwrap();
                let v = [(q[0] - pos[0]) as f64, (q[1] - pos[1]) as f64];
                let w = geom::rotate(v, d);
                set_point(
                    p,
                    [pos[0] + w[0].round() as i64, pos[1] + w[1].round() as i64],
                );
            }),
            _ => {}
        }
    }
    Ok(())
}

/// Flip a footprint list in place (KiCad's left-right flip).
pub(crate) fn flip_list(fp: &mut List, copper: usize) -> Result<()> {
    let (x, y, r) = placement(fp)?;
    let pos = [(x * 1e6).round() as i64, (y * 1e6).round() as i64];
    set_nums(
        fp.child_mut("at").unwrap(),
        &[x, y, norm180(180.0 - r)],
        false,
    );
    flip_layers(fp, copper);
    for c in fp.items.iter_mut().skip(1) {
        let Some(l) = c.as_list_mut() else { continue };
        match l.head() {
            Some("pad") => flip_pad(l),
            Some("property" | "fp_text") => {
                if let Some(at) = l.child_mut("at") {
                    let v = nums(at);
                    if v.len() >= 2 {
                        let a = v.get(2).copied().unwrap_or(0.0);
                        set_nums(at, &[v[0], clean(-v[1]), norm360(-a)], false);
                    }
                }
                // Only a text on a sided layer reads mirrored from the other side.
                if on_sided_layer(l) {
                    toggle_mirror(l);
                }
                keep_upright(l);
            }
            Some("fp_text_box") => {
                for_points(l, &mut |p| {
                    let q = point_nm(p).unwrap();
                    set_point(p, [q[0], -q[1]]);
                });
                // A text box keeps its angle in the footprint's frame; flipped, it reads 180 - a (KiCad 10).
                let a = l
                    .child("angle")
                    .and_then(|a| nums(a).first().copied())
                    .unwrap_or(0.0);
                if let Some(al) = l.child_mut("angle") {
                    set_nums(al, &[norm180(180.0 - a)], true);
                } else {
                    let at = l
                        .items
                        .iter()
                        .position(|n| n.head() == Some("layer"))
                        .unwrap_or(l.items.len());
                    let pre = l.items.get(at).map_or(" ".into(), |n| n.pre.clone());
                    l.items.insert(
                        at,
                        crate::sexpr::Node {
                            pre,
                            ..crate::sexpr::Node::list("angle", vec![Atom::number(180.0)])
                        },
                    );
                }
                if on_sided_layer(l) {
                    toggle_mirror(l);
                }
            }
            Some("fp_line" | "fp_arc" | "fp_circle" | "fp_rect" | "fp_poly" | "fp_curve") => {
                mirror_drawing(l)
            }
            Some("zone") => for_points(l, &mut |p| {
                let q = point_nm(p).unwrap();
                set_point(p, [2 * pos[0] - q[0], q[1]]);
            }),
            _ => {}
        }
    }
    Ok(())
}

/// Whether a text sits on a front or back layer (only those read mirrored from the other side).
fn on_sided_layer(l: &List) -> bool {
    l.child("layer").and_then(|y| y.arg(0)).is_some_and(|a| {
        let t = a.text();
        t.starts_with("F.") || t.starts_with("B.")
    })
}

/// A drawing mirrored top to bottom in its frame. A three-point arc swaps its ends, as KiCad does, so it still
/// runs the same way round; a KiCad 5 arc (centre, start, angle) turns the other way.
fn mirror_drawing(l: &mut List) {
    for_points(l, &mut |p| {
        let q = point_nm(p).unwrap();
        set_point(p, [q[0], -q[1]]);
    });
    if matches!(l.head(), Some("fp_arc" | "gr_arc")) && l.child("mid").is_some() {
        let s = l.items.iter().position(|n| n.head() == Some("start"));
        let e = l.items.iter().position(|n| n.head() == Some("end"));
        if let (Some(s), Some(e)) = (s, e) {
            let (a, b) = (l.items[s].kind.clone(), l.items[e].kind.clone());
            l.items[s].kind = b;
            l.items[e].kind = a;
            for i in [s, e] {
                if let Some(x) = l.items[i].as_list_mut() {
                    x.items[0].kind = crate::sexpr::Kind::Atom(Atom::symbol(if i == s {
                        "start"
                    } else {
                        "end"
                    }));
                }
            }
        }
    } else if let Some(a) = l.child_mut("angle") {
        if let Some(v) = nums(a).first().copied() {
            set_nums(a, &[clean(-v)], true);
        }
    }
}

/// A pad's shape details mirrored top to bottom in the pad's frame: a trapezoid's delta, chamfered corners and
/// custom primitives. Applied to the pad and to each of its padstack's layer entries.
fn mirror_shape(l: &mut List) {
    if let Some(o) = l.child_mut("rect_delta") {
        if let Some(p) = point_nm(o) {
            set_point(o, [p[0], -p[1]]);
        }
    }
    if let Some(c) = l.child_mut("chamfer") {
        for a in c.items.iter_mut().skip(1) {
            let Some(t) = a.as_atom().map(|x| x.raw.to_string()) else {
                continue;
            };
            let swapped = match t.as_str() {
                "top_left" => "bottom_left",
                "bottom_left" => "top_left",
                "top_right" => "bottom_right",
                "bottom_right" => "top_right",
                _ => continue,
            };
            a.kind = crate::sexpr::Kind::Atom(Atom::symbol(swapped));
        }
    }
    if let Some(p) = l.child_mut("primitives") {
        for n in p.items.iter_mut().skip(1) {
            if let Some(g) = n.as_list_mut() {
                mirror_drawing(g);
            }
        }
    }
}

/// A pad flipped in its footprint's frame: its position, angle and every shape detail mirror top to bottom.
fn flip_pad(l: &mut List) {
    if let Some(at) = l.child_mut("at") {
        let v = nums(at);
        if v.len() >= 2 {
            let a = v.get(2).copied().unwrap_or(0.0);
            set_nums(at, &[v[0], clean(-v[1]), norm360(180.0 - a)], false);
        }
    }
    // The hole's offset and a trapezoid's delta are in the pad's own frame.
    if let Some(o) = l.child_mut("drill").and_then(|d| d.child_mut("offset")) {
        if let Some(p) = point_nm(o) {
            set_point(o, [p[0], -p[1]]);
        }
    }
    mirror_shape(l);
    if let Some(stack) = l.child_mut("padstack") {
        for n in stack.items.iter_mut().skip(1) {
            if let Some(e) = n.as_list_mut().filter(|e| e.head() == Some("layer")) {
                mirror_shape(e);
            }
        }
    }
    swap_front_and_back(l);
}

/// Whether a footprint text is "unlocked": KiCad 10 writes `(unlocked yes)` for a text that does not keep
/// upright; older files write a bare `unlocked` in the text or in its `(at ..)`.
fn unlocked(l: &List) -> bool {
    let bare = |l: &List| {
        l.args()
            .iter()
            .any(|n| n.as_atom().is_some_and(|a| a.raw == "unlocked"))
    };
    bare(l)
        || l.child("at").is_some_and(bare)
        || l.child("unlocked")
            .is_some_and(|u| u.arg(0).is_none_or(|a| a.raw == "yes"))
}

/// KiCad's `PCB_TEXT::KeepUpright` after a footprint edit: a locked text whose angle reads upside down (in
/// [180, 360)) turns half a turn, and its justification swaps (left and right, top and bottom), so it stays where
/// it was on the board.
fn keep_upright(l: &mut List) {
    if unlocked(l) {
        return;
    }
    let Some(at) = l.child_mut("at") else { return };
    let v = nums(at);
    if v.len() < 3 || v[2] < 180.0 {
        return;
    }
    set_nums(at, &[v[0], v[1], norm360(v[2] - 180.0)], false);
    if let Some(j) = l.child_mut("effects").and_then(|e| e.child_mut("justify")) {
        for a in j.items.iter_mut().skip(1) {
            let swapped = match a.as_atom().map(|x| x.raw.as_ref()) {
                Some("left") => "right",
                Some("right") => "left",
                Some("top") => "bottom",
                Some("bottom") => "top",
                _ => continue,
            };
            a.kind = crate::sexpr::Kind::Atom(Atom::symbol(swapped));
        }
    }
}

/// Toggle `mirror` in a text's `(effects (justify ..))`.
fn toggle_mirror(l: &mut List) {
    if l.child("effects").is_none() {
        l.items.push(crate::sexpr::Node {
            pre: " ".into(),
            ..crate::sexpr::Node::list("effects", vec![])
        });
    }
    let e = l.child_mut("effects").unwrap();
    if let Some(j) = e.child_mut("justify") {
        if let Some(i) = j
            .items
            .iter()
            .position(|n| n.as_atom().is_some_and(|a| a.raw == "mirror"))
        {
            j.items.remove(i);
            if j.items.len() == 1 {
                e.items.retain(|n| n.head() != Some("justify"));
            }
        } else {
            j.items
                .push(crate::sexpr::Node::atom(" ", Atom::symbol("mirror")));
        }
    } else {
        e.items.push(crate::sexpr::Node {
            pre: " ".into(),
            ..crate::sexpr::Node::list("justify", vec![Atom::symbol("mirror")])
        });
    }
}

/// The per-layer shape fields of a pad (`front_inner_back` keeps the front's in the pad itself and the back's in
/// its padstack's `B.Cu` entry; after the layer names swapped, that entry is the `F.Cu` one).
const SHAPE_FIELDS: [&str; 7] = [
    "size",
    "rect_delta",
    "roundrect_rratio",
    "chamfer_ratio",
    "chamfer",
    "options",
    "primitives",
];

/// A `front_inner_back` pad flipped: the front shape (in the pad) and the back shape (in the padstack) trade
/// places, so the front shape ends up on the back.
fn swap_front_and_back(pad: &mut List) {
    let is_fib = pad
        .child("padstack")
        .and_then(|s| s.child("mode"))
        .and_then(|m| m.arg(0))
        .is_some_and(|a| a.raw == "front_inner_back");
    if !is_fib {
        return;
    }
    // The entry was "B.Cu" in the file; flip_layers has renamed it already.
    let Some(stack) = pad.child_mut("padstack") else {
        return;
    };
    let Some(ei) = stack.items.iter().position(|n| {
        n.as_list().is_some_and(|l| {
            l.head() == Some("layer") && l.arg(0).is_some_and(|a| a.text() == "F.Cu")
        })
    }) else {
        return;
    };
    let entry = stack.items[ei].as_list_mut().unwrap();
    entry.items[1].kind = crate::sexpr::Kind::Atom(Atom::string("B.Cu"));
    let take = |l: &mut List| -> Vec<crate::sexpr::Node> {
        let (keep, out): (Vec<_>, Vec<_>) = l
            .items
            .drain(1..)
            .partition(|n| !n.head().is_some_and(|h| SHAPE_FIELDS.contains(&h)));
        l.items.extend(keep);
        out
    };
    let back_fields = take(entry);
    let back_shape = entry.child("shape").and_then(|s| s.arg(0)).cloned();
    let front_shape = pad.arg(2).cloned();
    let front_fields = take(pad);
    // Into the entry: the front's shape and fields.
    let stack = pad.child_mut("padstack").unwrap();
    let entry = stack.items[ei].as_list_mut().unwrap();
    if let (Some(s), Some(fs)) = (entry.child_mut("shape"), front_shape) {
        s.items[1].kind = crate::sexpr::Kind::Atom(fs);
    }
    entry.items.extend(front_fields);
    // Into the pad: the back's, after its (at) where the shape fields go.
    if let Some(bs) = back_shape {
        pad.items[3].kind = crate::sexpr::Kind::Atom(bs);
    }
    let at = pad
        .items
        .iter()
        .position(|n| n.head() == Some("at"))
        .map_or(pad.items.len(), |i| i + 1);
    for (k, n) in back_fields.into_iter().enumerate() {
        pad.items.insert(at + k, n);
    }
}

/// Move a footprint list to `to` (nm), keeping its rotation; its zones (board coordinates) move with it.
pub(crate) fn move_list(fp: &mut List, to: [i64; 2]) -> Result<()> {
    let (x, y, r) = placement(fp)?;
    let from = [(x * 1e6).round() as i64, (y * 1e6).round() as i64];
    let d = [to[0] - from[0], to[1] - from[1]];
    let at = fp.child_mut("at").unwrap();
    let tail: Vec<_> = at.items.drain(1 + nums(at).len()..).collect();
    at.items.truncate(1);
    at.items
        .push(crate::sexpr::Node::atom(" ", Atom::mm(to[0])));
    at.items
        .push(crate::sexpr::Node::atom(" ", Atom::mm(to[1])));
    if r != 0.0 {
        at.items
            .push(crate::sexpr::Node::atom(" ", Atom::number(r)));
    }
    at.items.extend(tail);
    for c in fp.items.iter_mut().skip(1) {
        let Some(l) = c.as_list_mut() else { continue };
        if l.head() == Some("zone") {
            for_points(l, &mut |p| {
                let q = point_nm(p).unwrap();
                set_point(p, [q[0] + d[0], q[1] + d[1]]);
            });
        }
    }
    Ok(())
}
