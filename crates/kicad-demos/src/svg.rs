//! An SVG view of a board: outline, copper pads and tracks per layer, vias, holes. Parts named in `highlight`
//! get an outline box, so a change report can point at them.

use crate::{extent, BoardDump};
use kicad_pcb::dump::Polygon;
use std::collections::BTreeSet;
use std::fmt::Write as _;

fn color(layer: &str) -> &'static str {
    match layer {
        "F.Cu" => "#c83434",
        "B.Cu" => "#4d7fc4",
        l if l.ends_with(".Cu") => "#c2c200",
        _ => "#888",
    }
}

fn path(p: &Polygon) -> String {
    let mut s = String::new();
    for ring in std::iter::once(&p.outer).chain(&p.holes) {
        for (i, q) in ring.iter().enumerate() {
            let _ = write!(s, "{}{} {} ", if i == 0 { "M" } else { "L" }, q[0], q[1]);
        }
        s.push('Z');
    }
    s
}

/// The board as an SVG document, in nanometre user units (scaled by the viewer).
pub fn render(d: &BoardDump, highlight: &BTreeSet<String>) -> String {
    let (lo, hi) = extent(d);
    let pad = 1_000_000;
    let (x, y, w, h) = (
        lo[0] - pad,
        lo[1] - pad,
        hi[0] - lo[0] + 2 * pad,
        hi[1] - lo[1] + 2 * pad,
    );
    let mut s = String::new();
    let _ = write!(
        s,
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{x} {y} {w} {h}" style="background:#0e2a1c">"##
    );
    for p in &d.board.outline {
        let _ = write!(
            s,
            r##"<path d="{}" fill="#123a26" fill-rule="evenodd" stroke="#d8c25a" stroke-width="150000"/>"##,
            path(p)
        );
    }
    // Back copper first, so front copper draws on top.
    let mut layers: Vec<&str> = d
        .board
        .layers
        .iter()
        .map(|l| l.name.as_str())
        .filter(|l| l.ends_with(".Cu"))
        .collect();
    layers.sort_by_key(|l| match *l {
        "B.Cu" => 0,
        "F.Cu" => 2,
        _ => 1,
    });
    for layer in layers {
        let c = color(layer);
        let _ = write!(
            s,
            r##"<g opacity="0.75" fill="{c}" stroke="{c}" stroke-linecap="round">"##
        );
        for t in d.tracks.iter().filter(|t| t.layer == layer) {
            let _ = write!(
                s,
                r##"<line x1="{}" y1="{}" x2="{}" y2="{}" stroke-width="{}"/>"##,
                t.start[0], t.start[1], t.end[0], t.end[1], t.width
            );
        }
        for a in d.arcs.iter().filter(|a| a.layer == layer) {
            let _ = write!(
                s,
                r##"<polyline points="{},{} {},{} {},{}" fill="none" stroke-width="{}"/>"##,
                a.start[0], a.start[1], a.mid[0], a.mid[1], a.end[0], a.end[1], a.width
            );
        }
        for p in d.footprints.iter().flat_map(|f| &f.pads) {
            for poly in p.polygons.get(layer).into_iter().flatten() {
                let _ = write!(s, r##"<path d="{}" stroke="none"/>"##, path(poly));
            }
        }
        s.push_str("</g>");
    }
    for v in &d.vias {
        let _ = write!(
            s,
            r##"<circle cx="{}" cy="{}" r="{}" fill="#b5b5b5"/><circle cx="{}" cy="{}" r="{}" fill="#0e2a1c"/>"##,
            v.position[0],
            v.position[1],
            v.diameter / 2,
            v.position[0],
            v.position[1],
            v.drill / 2
        );
    }
    for p in d.footprints.iter().flat_map(|f| &f.pads) {
        if let Some(dr) = &p.drill {
            let r = dr.size[0].min(dr.size[1]) / 2;
            let _ = write!(
                s,
                r##"<circle cx="{}" cy="{}" r="{r}" fill="#0e2a1c"/>"##,
                p.position[0], p.position[1]
            );
        }
    }
    for f in d
        .footprints
        .iter()
        .filter(|f| highlight.contains(&f.reference))
    {
        let pts: Vec<[i64; 2]> = f
            .pads
            .iter()
            .map(|p| p.position)
            .chain([f.position])
            .collect();
        let (mut a, mut b) = ([i64::MAX; 2], [i64::MIN; 2]);
        for q in &pts {
            for i in 0..2 {
                a[i] = a[i].min(q[i]);
                b[i] = b[i].max(q[i]);
            }
        }
        let m = 1_000_000;
        let _ = write!(
            s,
            r##"<rect x="{}" y="{}" width="{}" height="{}" fill="none" stroke="#ffd400" stroke-width="250000" stroke-dasharray="600000 300000"/>"##,
            a[0] - m,
            a[1] - m,
            b[0] - a[0] + 2 * m,
            b[1] - a[1] + 2 * m
        );
    }
    s.push_str("</svg>");
    s
}
