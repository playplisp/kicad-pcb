//! Corpus helpers shared by the integration tests.
#![allow(dead_code)]

use std::path::PathBuf;

pub fn cache() -> PathBuf {
    match std::env::var_os("KICAD_PCB_CORPUS") {
        Some(p) => PathBuf::from(p),
        None => {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".cache/kicad-pcb")
        }
    }
}

/// Folders in the cache that hold test output, not corpus boards (the writer test's `written/`).
/// Folders under the cache that hold test output, not corpus boards: dumps, written copies and work boards.
pub const OUTPUT_DIRS: [&str; 4] = ["dumps", "written", "work", "extra-dumps"];

/// Every `.kicad_pcb` under the cache, sorted, test output folders left out. `KICAD_PCB_CORPUS_LIMIT` caps the count.
pub fn boards() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![cache()];
    let root = cache();
    while let Some(d) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                let output = d == root
                    && p.file_name()
                        .is_some_and(|n| OUTPUT_DIRS.iter().any(|o| n == *o));
                if !output {
                    todo.push(p);
                }
            } else if p.extension().is_some_and(|e| e == "kicad_pcb") {
                out.push(p);
            }
        }
    }
    if let Some(m) = Manifest::load() {
        out.retain(|p| m.wanted(&root, p));
    }
    out.sort();
    if let Some(n) = std::env::var("KICAD_PCB_CORPUS_LIMIT")
        .ok()
        .and_then(|s| s.parse().ok())
    {
        out.truncate(n);
    }
    if out.is_empty() {
        eprintln!(
            "no .kicad_pcb files under {}: corpus tests skipped",
            cache().display()
        );
    }
    out
}

/// The corpus manifest (`data/tier0-manifest.json`, lane C): which fetched boards are kept.
struct Manifest {
    /// `<org>/<repo>@<sha>/<path, extension .kicad_pcb>` → kept.
    kept: std::collections::BTreeMap<String, bool>,
}

impl Manifest {
    /// The manifest from `KICAD_PCB_CORPUS_MANIFEST`, else the repo's `data/tier0-manifest.json`; `None` when there is
    /// none or `KICAD_PCB_CORPUS_ALL` is set.
    fn load() -> Option<Manifest> {
        if std::env::var_os("KICAD_PCB_CORPUS_ALL").is_some() {
            return None;
        }
        let path = std::env::var_os("KICAD_PCB_CORPUS_MANIFEST")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data/tier0-manifest.json")
            });
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
        let mut kept = std::collections::BTreeMap::new();
        for b in v["boards"].as_array()? {
            let (Some(org), Some(repo), Some(sha), Some(p)) = (
                b["org"].as_str(),
                b["repo"].as_str(),
                b["sha"].as_str(),
                b["path"].as_str(),
            ) else {
                continue;
            };
            let p = std::path::Path::new(p).with_extension("kicad_pcb");
            let key = format!(
                "{org}/{repo}@{sha}/{}",
                p.to_string_lossy().replace('\\', "/")
            );
            kept.insert(key, b["kept"].as_bool().unwrap_or(false));
        }
        Some(Manifest { kept })
    }

    /// Boards fetched into `<cache>/raw/` or converted into `<cache>/kicad/` (lane C's layout) are used only when
    /// the manifest lists them as kept; other boards in the cache are always used.
    fn wanted(&self, root: &std::path::Path, p: &std::path::Path) -> bool {
        let Ok(rel) = p.strip_prefix(root) else {
            return true;
        };
        let rel = rel.to_string_lossy().replace('\\', "/");
        let Some(key) = rel
            .strip_prefix("raw/")
            .or_else(|| rel.strip_prefix("kicad/"))
        else {
            return true;
        };
        self.kept.get(key).copied().unwrap_or(false)
    }
}

/// KiCad's dump of a board (made by a script inside KiCad), cached as `<cache>/dumps/<board stem>.json`.
pub fn kicad_dump(board: &std::path::Path) -> Option<serde_json::Value> {
    let stem = board.file_stem()?.to_string_lossy().into_owned();
    let text = std::fs::read_to_string(cache().join("dumps").join(format!("{stem}.json"))).ok()?;
    serde_json::from_str(&text).ok()
}

/// Boards that have a KiCad dump in the cache.
pub fn boards_with_dumps() -> Vec<(PathBuf, serde_json::Value)> {
    let v: Vec<_> = boards()
        .into_iter()
        .filter_map(|b| kicad_dump(&b).map(|d| (b, d)))
        .collect();
    if v.is_empty() {
        eprintln!(
            "no KiCad dumps under {}/dumps: KiCad comparison tests skipped",
            cache().display()
        );
    }
    v
}

/// Facts about a board the comparison needs besides the two dumps.
pub struct Facts {
    pub stem: String,
    /// The board's chord error (`max_error`), for curved outlines.
    pub max_error: f64,
    /// Whether any drawing (board or footprint) is on Edge.Cuts.
    pub has_edge_cuts: bool,
}

impl Facts {
    pub fn of(path: &std::path::Path, b: &kicad_pcb::Board) -> Facts {
        Facts {
            stem: path.file_stem().unwrap().to_string_lossy().into_owned(),
            max_error: b.max_error as f64,
            has_edge_cuts: b
                .graphics
                .iter()
                .chain(b.footprints.iter().flat_map(|f| &f.graphics))
                .any(|g| g.layer == "Edge.Cuts"),
        }
    }
}

/// Boards where KiCad itself changes what the file says while loading, so no reader can match its dump there.
/// The comparison leaves out the net of every track, arc and via on these boards; everything else is compared.
pub const KICAD_CHANGES_NETS: [(&str, &str); 2] = [
    (
        "8851_HW-U1-VCU118_REV2-0_071417",
        "file format 20260101 (a KiCad 9.99 development format): KiCad 10.0.8 gives 318 tracks, arcs and vias \
         another net than the one the file names",
    ),
    ("issue25670", "KiCad's own regression board for issue 25670: KiCad moves one via from net SIG to NET8 at load"),
];

/// A whole dump made ready for R1's comparison: the source block out, the documented allowances applied, and
/// lists whose ties the schema leaves open put in one order.
pub fn normalize(d: &serde_json::Value, facts: &Facts) -> serde_json::Value {
    let mut d = d.clone();
    let o = d.as_object_mut().unwrap();
    o.remove("source");
    // A board with no Edge.Cuts drawing has no outline; KiCad then dumps the bounding box of every item, text
    // included, and text extents need KiCad's font. Not compared.
    if !facts.has_edge_cuts {
        if let Some(b) = o.get_mut("board").and_then(|b| b.as_object_mut()) {
            b.remove("outline");
        }
    }
    if KICAD_CHANGES_NETS.iter().any(|(s, _)| *s == facts.stem) {
        for k in ["tracks", "arcs", "vias"] {
            for t in o
                .get_mut(k)
                .and_then(|v| v.as_array_mut())
                .into_iter()
                .flatten()
            {
                if let Some(t) = t.as_object_mut() {
                    t.remove("net");
                }
            }
            // The net is part of the sort key, so these lists are put back in one order on both sides.
            if let Some(a) = o.get_mut(k).and_then(|v| v.as_array_mut()) {
                a.sort_by_cached_key(|v| v.to_string());
            }
        }
    }
    // List order is compared as is: both sides break sort-key ties by content, then uuid.
    d
}

/// Tolerances: a KiCad vertex within 1 µm of our outline; ours within 1 µm plus
/// KiCad's chord error (the board's `max_error`, 5 µm by default) of KiCad's.
pub const TOL: f64 = 1_000.0;

fn polys(v: &serde_json::Value) -> Option<Vec<kicad_pcb::dump::Polygon>> {
    serde_json::from_value(v.clone()).ok()
}

/// Differences between our dump and KiCad's, by JSON path. Polygon lists are compared by distance, with
/// `kicad_error` the board's chord error.
pub fn diff(
    ours: &serde_json::Value,
    kicad: &serde_json::Value,
    path: &str,
    kicad_error: f64,
    out: &mut Vec<String>,
) {
    use serde_json::Value as V;
    let poly_key = ["polygons", "outline", "courtyard", "filled"]
        .iter()
        .any(|k| path.ends_with(k) || path.contains(&format!("{k}.")));
    if poly_key {
        if let (Some(a), Some(b)) = (polys(ours), polys(kicad)) {
            if let Err(e) = kicad_pcb::geom::outlines_match(&a, &b, TOL, kicad_error) {
                out.push(format!("{path}: {e}"));
            }
            return;
        }
        if let (Some(a), Some(b)) = (
            polys(&serde_json::json!([ours])),
            polys(&serde_json::json!([kicad])),
        ) {
            if let Err(e) = kicad_pcb::geom::outlines_match(&a, &b, TOL, kicad_error) {
                out.push(format!("{path}: {e}"));
            }
            return;
        }
    }
    // A drawn polygon's points: arcs in it become segments on both sides, by different rules.
    if path.ends_with(".points") && ours != kicad {
        let pts = |v: &V| {
            serde_json::from_value::<Vec<kicad_pcb::dump::Point>>(v.clone())
                .ok()
                .filter(|p| p.len() >= 3)
        };
        if let (Some(a), Some(b)) = (pts(ours), pts(kicad)) {
            let poly = |p: Vec<kicad_pcb::dump::Point>| {
                vec![kicad_pcb::dump::Polygon {
                    outer: p,
                    holes: vec![],
                }]
            };
            if let Err(e) = kicad_pcb::geom::outlines_match(&poly(a), &poly(b), TOL, kicad_error) {
                out.push(format!("{path}: {e}"));
            }
            return;
        }
    }
    match (ours, kicad) {
        (V::Object(a), V::Object(b)) => {
            let keys: std::collections::BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for k in keys {
                let p = format!("{path}.{k}");
                match (a.get(k), b.get(k)) {
                    // An object the file stores without a uuid gets a random one from KiCad at load.
                    (None | Some(V::Null), Some(_)) if k == "uuid" => {}
                    (Some(x), Some(y)) => diff(x, y, &p, kicad_error, out),
                    (x, y) => out.push(format!("{p}: ours {} / KiCad {}", short(x), short(y))),
                }
            }
        }
        (V::Array(a), V::Array(b)) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                let label = y
                    .get("reference")
                    .or(y.get("number"))
                    .and_then(|v| v.as_str())
                    .map(|s| format!("[{i}:{s}]"))
                    .unwrap_or(format!("[{i}]"));
                diff(x, y, &format!("{path}{label}"), kicad_error, out);
            }
        }
        (V::Array(a), V::Array(b)) => {
            out.push(format!("{path}: {} items, KiCad has {}", a.len(), b.len()))
        }
        (a, b) if a != b => out.push(format!(
            "{path}: ours {} / KiCad {}",
            short(Some(a)),
            short(Some(b))
        )),
        _ => {}
    }
}

fn short(v: Option<&serde_json::Value>) -> String {
    match v {
        None => "absent".into(),
        Some(v) => {
            let s = v.to_string();
            if s.len() > 80 {
                format!("{}…", &s[..80])
            } else {
                s
            }
        }
    }
}

/// A path with indices and labels removed, for grouping differences.
pub fn kind_of(d: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in d.split(':').next().unwrap_or(d).chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}
