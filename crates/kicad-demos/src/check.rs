//! A CI check for hardware repos: read a board with no KiCad and fail the build on the problems a reviewer
//! should not have to catch by eye. Each check can be turned off in the rules file.
//!
//! - `fab`: tracks, drills, vias and layers within the fab's limits (the same limits as `kicad-quote`)
//! - `outline`: the board has an outline on Edge.Cuts
//! - `references`: every part has a reference (not `R?` or `REF**`), and no two parts share one
//! - `values`: every part on the BOM has a value
//!
//! A part is a footprint with pads that is not board-only; logos and drawings are left out.
//! - `inside_outline`: every part's origin is inside the board outline
//! - `courtyards`: no two courtyards on the same side overlap (KiCad's own courtyard shapes)

use crate::quote::{quote, FabLimits};
use crate::{mm, BoardDump};
use kicad_pcb::dump::{FootprintAttr, Point, Polygon};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The rules file (`kicad-check --rules rules.json`). Every field is optional; a missing one keeps the default.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    pub fab: bool,
    pub outline: bool,
    pub references: bool,
    pub values: bool,
    pub inside_outline: bool,
    pub courtyards: bool,
    /// Fab limits in mm (defaults: a typical low-cost fab's standard process).
    pub min_track_mm: f64,
    pub min_drill_mm: f64,
    pub min_via_diameter_mm: f64,
    pub max_layers: usize,
    /// References to leave out of the part checks (fiducials, logos, mounting holes...).
    pub ignore: Vec<String>,
}

impl Default for Rules {
    fn default() -> Self {
        let f = FabLimits::default();
        Rules {
            fab: true,
            outline: true,
            references: true,
            values: true,
            inside_outline: true,
            courtyards: true,
            min_track_mm: mm(f.min_track),
            min_drill_mm: mm(f.min_drill),
            min_via_diameter_mm: mm(f.min_via_diameter),
            max_layers: f.max_layers,
            ignore: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    pub check: &'static str,
    /// The part the finding is about, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub file: String,
    pub parts_checked: usize,
    pub findings: Vec<Finding>,
}

pub fn check(d: &BoardDump, r: &Rules) -> Report {
    let mut out = Vec::new();
    let mut add = |check, reference: Option<&str>, message: String| {
        out.push(Finding {
            check,
            reference: reference.map(str::to_owned),
            message,
        })
    };
    let nm = |x: f64| (x * 1_000_000.0).round() as i64;
    if r.fab {
        let limits = FabLimits {
            min_track: nm(r.min_track_mm),
            min_drill: nm(r.min_drill_mm),
            min_via_diameter: nm(r.min_via_diameter_mm),
            max_layers: r.max_layers,
        };
        for f in quote(d, &limits).findings {
            if f != "no board outline on Edge.Cuts" {
                add("fab", None, f);
            }
        }
    }
    if r.outline && d.board.outline.is_empty() {
        add("outline", None, "no board outline on Edge.Cuts".into());
    }
    let parts: Vec<_> = d
        .footprints
        .iter()
        // A footprint with no pads (a logo, a drawing) or marked board-only is not a part.
        .filter(|f| !f.pads.is_empty() && !f.attributes.contains(&FootprintAttr::BoardOnly))
        .filter(|f| !r.ignore.contains(&f.reference))
        .collect();
    if r.references {
        let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
        for f in &parts {
            let refd = f.reference.trim();
            if refd.is_empty() || refd.ends_with('?') || refd.ends_with("**") {
                add(
                    "references",
                    Some(&f.reference),
                    format!("{} has no reference (not annotated)", name(f)),
                );
            } else {
                *seen.entry(refd).or_default() += 1;
            }
        }
        for (refd, n) in seen.into_iter().filter(|(_, n)| *n > 1) {
            add(
                "references",
                Some(refd),
                format!("{n} parts share the reference {refd}"),
            );
        }
    }
    if r.values {
        for f in parts
            .iter()
            .filter(|f| !f.attributes.contains(&FootprintAttr::ExcludeFromBom))
        {
            if f.value.as_deref().is_none_or(|v| v.trim().is_empty()) {
                add(
                    "values",
                    Some(&f.reference),
                    format!("{} has no value", name(f)),
                );
            }
        }
    }
    if r.inside_outline && !d.board.outline.is_empty() {
        for f in &parts {
            if !d.board.outline.iter().any(|p| inside(p, f.position)) {
                add(
                    "inside_outline",
                    Some(&f.reference),
                    format!(
                        "{} at ({:.2}, {:.2}) mm is outside the board outline",
                        f.reference,
                        mm(f.position[0]),
                        mm(f.position[1])
                    ),
                );
            }
        }
    }
    if r.courtyards {
        for side in ["F.CrtYd", "B.CrtYd"] {
            let yards: Vec<_> = parts
                .iter()
                .filter_map(|f| Some((f, f.courtyard.as_ref()?.get(side)?)))
                .filter(|(_, p)| !p.is_empty())
                .collect();
            for (i, (a, pa)) in yards.iter().enumerate() {
                for (b, pb) in &yards[i + 1..] {
                    if pa.iter().any(|x| pb.iter().any(|y| overlap(x, y))) {
                        add(
                            "courtyards",
                            Some(&a.reference),
                            format!(
                                "courtyards of {} and {} overlap on {side}",
                                a.reference, b.reference
                            ),
                        );
                    }
                }
            }
        }
    }
    Report {
        file: d.source.file.clone(),
        parts_checked: parts.len(),
        findings: out,
    }
}

/// A part as people know it: its reference, else its footprint, else where it sits.
fn name(f: &kicad_pcb::dump::Footprint) -> String {
    let at = format!("at ({:.2}, {:.2}) mm", mm(f.position[0]), mm(f.position[1]));
    match (f.reference.trim(), f.lib_id.as_str()) {
        (r, _) if !r.is_empty() && !r.ends_with("**") && !r.ends_with('?') => r.to_string(),
        (_, "") => format!("a part {at}"),
        (_, lib) => format!("{lib} {at}"),
    }
}

/// Point in polygon (even-odd over the outer ring, minus the holes). Points on an edge count as inside.
fn inside(p: &Polygon, q: Point) -> bool {
    in_ring(&p.outer, q) && !p.holes.iter().any(|h| in_ring(h, q) && !on_ring(h, q))
}

fn in_ring(ring: &[Point], q: Point) -> bool {
    if on_ring(ring, q) {
        return true;
    }
    let mut c = false;
    for (a, b) in edges(ring) {
        if (a[1] > q[1]) != (b[1] > q[1]) {
            let x =
                a[0] as f64 + (q[1] - a[1]) as f64 * (b[0] - a[0]) as f64 / (b[1] - a[1]) as f64;
            if (q[0] as f64) < x {
                c = !c;
            }
        }
    }
    c
}

fn on_ring(ring: &[Point], q: Point) -> bool {
    edges(ring).any(|(a, b)| cross(a, b, q) == 0 && within(a, b, q))
}

fn edges(ring: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    (0..ring.len()).map(move |i| (ring[i], ring[(i + 1) % ring.len()]))
}

fn cross(a: Point, b: Point, c: Point) -> i128 {
    (b[0] - a[0]) as i128 * (c[1] - a[1]) as i128 - (b[1] - a[1]) as i128 * (c[0] - a[0]) as i128
}

fn within(a: Point, b: Point, q: Point) -> bool {
    a[0].min(b[0]) <= q[0]
        && q[0] <= a[0].max(b[0])
        && a[1].min(b[1]) <= q[1]
        && q[1] <= a[1].max(b[1])
}

/// Two courtyards overlap when their edges cross properly, or a point of one lies strictly inside the other.
/// The points tried are each ring's vertices, edge midpoints and centroid, so courtyards that share an edge
/// line (parts in a row, or two parts stacked on the same spot) are caught too. Edges that only touch do not
/// count, as in KiCad (it shrinks courtyards by 5 µm before testing).
fn overlap(a: &Polygon, b: &Polygon) -> bool {
    if a.outer.len() < 3 || b.outer.len() < 3 {
        return false;
    }
    let (alo, ahi) = bbox(&a.outer);
    let (blo, bhi) = bbox(&b.outer);
    if ahi[0] <= blo[0] || bhi[0] <= alo[0] || ahi[1] <= blo[1] || bhi[1] <= alo[1] {
        return false;
    }
    let proper = |(p, q): (Point, Point), (r, s): (Point, Point)| {
        let (d1, d2) = (cross(r, s, p).signum(), cross(r, s, q).signum());
        let (d3, d4) = (cross(p, q, r).signum(), cross(p, q, s).signum());
        d1 * d2 < 0 && d3 * d4 < 0
    };
    if edges(&a.outer).any(|e| edges(&b.outer).any(|f| proper(e, f))) {
        return true;
    }
    let strictly = |ring: &[Point], q: Point| in_ring(ring, q) && !on_ring(ring, q);
    let probes = |ring: &[Point]| {
        let mut v: Vec<Point> = ring.to_vec();
        v.extend(edges(ring).map(|(p, q)| [(p[0] + q[0]) / 2, (p[1] + q[1]) / 2]));
        let c = centroid(ring);
        if strictly(ring, c) {
            v.push(c);
        }
        v
    };
    probes(&a.outer).into_iter().any(|q| strictly(&b.outer, q))
        || probes(&b.outer).into_iter().any(|q| strictly(&a.outer, q))
}

fn bbox(ring: &[Point]) -> (Point, Point) {
    let mut lo = [i64::MAX; 2];
    let mut hi = [i64::MIN; 2];
    for p in ring {
        for i in 0..2 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    (lo, hi)
}

/// The area centroid of a ring (the vertex mean if the ring has no area).
fn centroid(ring: &[Point]) -> Point {
    let (mut a, mut cx, mut cy) = (0.0f64, 0.0f64, 0.0f64);
    for (p, q) in edges(ring) {
        let w = p[0] as f64 * q[1] as f64 - q[0] as f64 * p[1] as f64;
        a += w;
        cx += (p[0] + q[0]) as f64 * w;
        cy += (p[1] + q[1]) as f64 * w;
    }
    if a == 0.0 {
        let n = ring.len() as i64;
        return [
            ring.iter().map(|p| p[0]).sum::<i64>() / n,
            ring.iter().map(|p| p[1]).sum::<i64>() / n,
        ];
    }
    [
        (cx / (3.0 * a)).round() as i64,
        (cy / (3.0 * a)).round() as i64,
    ]
}

/// GitHub Actions annotations, one per finding, so they show on the pull request's changed files.
pub fn github_annotations(path: &str, r: &Report) -> String {
    r.findings
        .iter()
        .map(|f| {
            format!(
                "::error file={},title=kicad-check {}::{}\n",
                esc_prop(path),
                f.check,
                esc_data(&f.message)
            )
        })
        .collect()
}

/// Escaping for a workflow command's message (GitHub's `escapeData`).
fn esc_data(s: &str) -> String {
    s.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

/// Escaping for a workflow command's property, such as `file=` (GitHub's `escapeProperty`).
fn esc_prop(s: &str) -> String {
    esc_data(s).replace(':', "%3A").replace(',', "%2C")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sq(x0: i64, y0: i64, s: i64) -> Polygon {
        Polygon {
            outer: vec![[x0, y0], [x0 + s, y0], [x0 + s, y0 + s], [x0, y0 + s]],
            holes: vec![],
        }
    }

    #[test]
    fn courtyards_overlap_only_when_they_cross_or_nest() {
        assert!(overlap(&sq(0, 0, 10), &sq(5, 5, 10)));
        assert!(overlap(&sq(0, 0, 10), &sq(2, 2, 3)));
        assert!(!overlap(&sq(0, 0, 10), &sq(10, 0, 10)), "touching edges");
        assert!(!overlap(&sq(0, 0, 10), &sq(20, 0, 10)));
        assert!(
            overlap(&sq(0, 0, 10), &sq(5, 0, 10)),
            "in a row, sharing edge lines"
        );
        assert!(
            overlap(&sq(0, 0, 10), &sq(0, 0, 10)),
            "stacked on the same spot"
        );
        assert!(
            !overlap(&sq(0, 0, 10), &sq(0, 10, 10)),
            "touching, sharing an edge"
        );
    }

    #[test]
    fn inside_the_outline_minus_holes() {
        let mut p = sq(0, 0, 100);
        p.holes.push(sq(40, 40, 20).outer);
        assert!(inside(&p, [10, 10]));
        assert!(inside(&p, [0, 50]), "on the edge");
        assert!(!inside(&p, [50, 50]), "in a hole");
        assert!(!inside(&p, [150, 50]));
    }
}
