//! A fab quote and manufacturability check from the board file alone: size, copper layers, holes, parts, and
//! the smallest features against a typical low-cost fab's limits. A server can run this with no KiCad.

use crate::{extent, mm, BoardDump};
use kicad_pcb::dump::{FootprintAttr, PadKind, Side};
use serde::Serialize;
use std::collections::BTreeMap;

/// A typical low-cost fab's standard limits, in nm. Numbers are defaults to check against your fab's own page.
#[derive(Debug, Clone, Serialize)]
pub struct FabLimits {
    pub min_track: i64,
    pub min_drill: i64,
    pub min_via_diameter: i64,
    pub max_layers: usize,
}

impl Default for FabLimits {
    fn default() -> Self {
        FabLimits {
            min_track: 127_000,
            min_drill: 300_000,
            min_via_diameter: 500_000,
            max_layers: 6,
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Quote {
    pub file: String,
    pub width_mm: f64,
    pub height_mm: f64,
    pub area_cm2: f64,
    pub copper_layers: usize,
    pub thickness_mm: f64,
    pub parts: usize,
    pub smd_parts: usize,
    pub through_hole_parts: usize,
    pub parts_on_back: usize,
    pub dnp_parts: usize,
    pub vias: usize,
    pub plated_holes: usize,
    pub unplated_holes: usize,
    /// Drill diameter in mm → count (pads and vias).
    pub drills: BTreeMap<String, usize>,
    pub min_track_mm: Option<f64>,
    pub min_drill_mm: Option<f64>,
    pub min_via_diameter_mm: Option<f64>,
    pub nets: usize,
    /// Manufacturability findings against `FabLimits`; empty when the board fits the standard process.
    pub findings: Vec<String>,
}

pub fn quote(d: &BoardDump, limits: &FabLimits) -> Quote {
    let (lo, hi) = extent(d);
    let (w, h) = (mm(hi[0] - lo[0]), mm(hi[1] - lo[1]));
    let copper = d
        .board
        .layers
        .iter()
        .filter(|l| l.name.ends_with(".Cu"))
        .count();
    let has = |f: &kicad_pcb::dump::Footprint, a: FootprintAttr| f.attributes.contains(&a);
    let parts: Vec<_> = d
        .footprints
        .iter()
        .filter(|f| !has(f, FootprintAttr::BoardOnly))
        .collect();
    let mut drills: BTreeMap<String, usize> = BTreeMap::new();
    let mut add_drill = |nm: i64| *drills.entry(format!("{:.2}", mm(nm))).or_default() += 1;
    let (mut plated, mut unplated) = (0, 0);
    let mut min_drill: Option<i64> = None;
    for p in d.footprints.iter().flat_map(|f| &f.pads) {
        if let Some(dr) = &p.drill {
            let size = dr.size[0].min(dr.size[1]);
            add_drill(size);
            min_drill = Some(min_drill.map_or(size, |m| m.min(size)));
            match p.kind {
                PadKind::NpThruHole => unplated += 1,
                _ => plated += 1,
            }
        }
    }
    for v in &d.vias {
        add_drill(v.drill);
        min_drill = Some(min_drill.map_or(v.drill, |m| m.min(v.drill)));
    }
    let min_track = d
        .tracks
        .iter()
        .map(|t| t.width)
        .chain(d.arcs.iter().map(|a| a.width))
        .min();
    let min_via = d.vias.iter().map(|v| v.diameter).min();
    let mut findings = Vec::new();
    if let Some(t) = min_track.filter(|t| *t < limits.min_track) {
        findings.push(format!(
            "track {:.3} mm is below the standard {:.3} mm",
            mm(t),
            mm(limits.min_track)
        ));
    }
    if let Some(dr) = min_drill.filter(|x| *x < limits.min_drill) {
        findings.push(format!(
            "drill {:.3} mm is below the standard {:.3} mm",
            mm(dr),
            mm(limits.min_drill)
        ));
    }
    if let Some(v) = min_via.filter(|x| *x < limits.min_via_diameter) {
        findings.push(format!(
            "via {:.3} mm is below the standard {:.3} mm",
            mm(v),
            mm(limits.min_via_diameter)
        ));
    }
    if copper > limits.max_layers {
        findings.push(format!(
            "{copper} copper layers; the standard process stops at {}",
            limits.max_layers
        ));
    }
    if d.board.outline.is_empty() {
        findings.push("no board outline on Edge.Cuts".into());
    }
    Quote {
        file: d.source.file.clone(),
        width_mm: round2(w),
        height_mm: round2(h),
        area_cm2: round2(w * h / 100.0),
        copper_layers: copper,
        thickness_mm: round2(mm(d.board.thickness)),
        parts: parts.len(),
        smd_parts: parts.iter().filter(|f| has(f, FootprintAttr::Smd)).count(),
        through_hole_parts: parts
            .iter()
            .filter(|f| has(f, FootprintAttr::ThroughHole))
            .count(),
        parts_on_back: parts.iter().filter(|f| f.side == Side::Back).count(),
        dnp_parts: parts.iter().filter(|f| has(f, FootprintAttr::Dnp)).count(),
        vias: d.vias.len(),
        plated_holes: plated + d.vias.len(),
        unplated_holes: unplated,
        drills,
        min_track_mm: min_track.map(mm),
        min_drill_mm: min_drill.map(mm),
        min_via_diameter_mm: min_via.map(mm),
        nets: d.nets.len(),
        findings,
    }
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}
