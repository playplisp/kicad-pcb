//! Small tools built only on the KiCad board library (no KiCad install needed): a fab quote and
//! manufacturability check, a change report between two board versions, an SVG view of a board, batch edits,
//! and boards built from a short spec.
//! Everything works from the library's canonical dump, so the same code runs in a CLI, a server or the browser.

pub mod batch;
pub mod check;
pub mod diff;
pub mod generate;
pub mod quote;
pub mod svg;

pub use kicad_pcb::dump::BoardDump;

/// Millimetres from nanometres, for people.
pub fn mm(nm: i64) -> f64 {
    nm as f64 / 1_000_000.0
}

/// Bounding box of the board outline (or of everything, if there is no outline): (min, max) in nm.
pub fn extent(d: &BoardDump) -> ([i64; 2], [i64; 2]) {
    fn grow(lo: &mut [i64; 2], hi: &mut [i64; 2], p: &[i64; 2]) {
        for i in 0..2 {
            lo[i] = lo[i].min(p[i]);
            hi[i] = hi[i].max(p[i]);
        }
    }
    let mut lo = [i64::MAX; 2];
    let mut hi = [i64::MIN; 2];
    for p in d.board.outline.iter().flat_map(|p| &p.outer) {
        grow(&mut lo, &mut hi, p);
    }
    if lo[0] == i64::MAX {
        for f in &d.footprints {
            grow(&mut lo, &mut hi, &f.position);
        }
        for t in &d.tracks {
            grow(&mut lo, &mut hi, &t.start);
            grow(&mut lo, &mut hi, &t.end);
        }
    }
    if lo[0] == i64::MAX {
        return ([0, 0], [0, 0]);
    }
    (lo, hi)
}
