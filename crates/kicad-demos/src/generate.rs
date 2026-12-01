//! Boards from code: a short JSON spec (board size, parts, nets) becomes a `.kicad_pcb` that KiCad opens, with
//! the outline drawn, every part placed and every pad on its net. The tracks are left to KiCad.
//!
//! ```json
//! {
//!   "board": { "width_mm": 30, "height_mm": 20 },
//!   "parts": [
//!     { "ref": "R1", "footprint": "R_0805.kicad_mod", "lib_id": "Demo:R_0805", "value": "10k",
//!       "x_mm": 15, "y_mm": 7, "rot": 0, "side": "front" }
//!   ],
//!   "nets": { "VIN": ["J1.1", "R1.1"] }
//! }
//! ```
//!
//! `footprint` is a `.kicad_mod` file, relative to the spec. `rot` is the orientation KiCad shows, in degrees;
//! `side` is `front` (the default) or `back`. A pad is `<ref>.<pad number>`. The outline's top left corner is
//! at (0, 0).

use kicad_pcb::{Board, Placement};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

const MM: f64 = 1_000_000.0;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub board: Outline,
    pub parts: Vec<Part>,
    /// Net name to its pads, `<ref>.<pad number>`, in the spec's order. A name given twice is an error.
    #[serde(default, deserialize_with = "unique_keys")]
    pub nets: Vec<(String, Vec<String>)>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outline {
    pub width_mm: f64,
    pub height_mm: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    #[serde(rename = "ref")]
    pub reference: String,
    /// The `.kicad_mod` file, relative to the spec.
    pub footprint: String,
    /// The library name KiCad shows (`Library:Name`); the file's name when left out.
    #[serde(default)]
    pub lib_id: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    pub x_mm: f64,
    pub y_mm: f64,
    #[serde(default)]
    pub rot: f64,
    #[serde(default)]
    pub side: Side,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    #[default]
    Front,
    Back,
}

/// What was built, for people and scripts.
#[derive(Debug, Default, Serialize)]
pub struct Built {
    pub parts: usize,
    pub pads_on_nets: usize,
    pub nets: usize,
    pub width_mm: f64,
    pub height_mm: f64,
}

/// An empty two-layer board in KiCad 9's format, which KiCad 9 and 10 open.
const EMPTY_BOARD: &str = r#"(kicad_pcb
	(version 20241229)
	(generator "kicad-demos")
	(generator_version "9.0")
	(general
		(thickness 1.6)
		(legacy_teardrops no)
	)
	(paper "A4")
	(layers
		(0 "F.Cu" signal)
		(2 "B.Cu" signal)
		(9 "F.Adhes" user "F.Adhesive")
		(11 "B.Adhes" user "B.Adhesive")
		(13 "F.Paste" user)
		(15 "B.Paste" user)
		(5 "F.SilkS" user "F.Silkscreen")
		(7 "B.SilkS" user "B.Silkscreen")
		(1 "F.Mask" user)
		(3 "B.Mask" user)
		(17 "Dwgs.User" user "User.Drawings")
		(19 "Cmts.User" user "User.Comments")
		(21 "Eco1.User" user "User.Eco1")
		(23 "Eco2.User" user "User.Eco2")
		(25 "Edge.Cuts" user)
		(27 "Margin" user)
		(31 "F.CrtYd" user "F.Courtyard")
		(29 "B.CrtYd" user "B.Courtyard")
		(35 "F.Fab" user)
		(33 "B.Fab" user)
	)
	(setup
		(pad_to_mask_clearance 0)
		(allow_soldermask_bridges_in_footprints no)
	)
	(net 0 "")
)
"#;

/// A JSON object read in order, refusing a key it has seen (serde's maps keep the last one silently).
fn unique_keys<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Vec<(String, Vec<String>)>, D::Error> {
    struct V;
    impl<'de> serde::de::Visitor<'de> for V {
        type Value = Vec<(String, Vec<String>)>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an object of net names to lists of pads")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut m: A,
        ) -> Result<Self::Value, A::Error> {
            let mut out: Vec<(String, Vec<String>)> = Vec::new();
            while let Some((k, v)) = m.next_entry::<String, Vec<String>>()? {
                if out.iter().any(|(x, _)| *x == k) {
                    return Err(serde::de::Error::custom(format!("net {k} is given twice")));
                }
                out.push((k, v));
            }
            Ok(out)
        }
    }
    d.deserialize_map(V)
}

/// The largest distance a spec may give, in mm (a metre: far beyond any board, far inside what nm can hold).
const MAX_MM: f64 = 1000.0;

/// A length in mm that a board can use.
fn sane_mm(v: f64) -> bool {
    v.is_finite() && v.abs() <= MAX_MM
}

/// The smallest ISO sheet the outline fits on with a margin, as KiCad names it.
fn paper(w: f64, h: f64) -> &'static str {
    let (long, short) = (w.max(h) + 20.0, w.min(h) + 20.0);
    [
        ("A4", 297.0, 210.0),
        ("A3", 420.0, 297.0),
        ("A2", 594.0, 420.0),
        ("A1", 841.0, 594.0),
    ]
    .iter()
    .find(|(_, l, s)| long <= *l && short <= *s)
    .map_or("A0", |(n, _, _)| n)
}

/// Reads a spec.
pub fn parse_spec(text: &str) -> Result<Spec, String> {
    serde_json::from_str(text).map_err(|e| e.to_string())
}

/// Builds the board a spec describes. `.kicad_mod` paths are read relative to `base`. Every pad a net names
/// must exist, and no pad may be on two nets.
pub fn build(spec: &Spec, base: &Path, name: &str) -> Result<(Board, Built), String> {
    let (w, h) = (spec.board.width_mm, spec.board.height_mm);
    if !(sane_mm(w) && sane_mm(h) && w > 0.0 && h > 0.0) {
        return Err(format!(
            "the board must have a size above 0 and at most {MAX_MM} mm, not {w} x {h} mm"
        ));
    }
    for (k, p) in spec.parts.iter().enumerate() {
        let r = &p.reference;
        if r.is_empty() || r.contains('.') || r.chars().any(char::is_whitespace) {
            return Err(format!(
                "part {}: {r:?} is not a reference (no dots or spaces)",
                k + 1
            ));
        }
        if spec.parts[..k].iter().any(|q| q.reference == *r) {
            return Err(format!("{r} is in the parts twice"));
        }
        if !(sane_mm(p.x_mm) && sane_mm(p.y_mm)) {
            return Err(format!("{r}: the position must be within {MAX_MM} mm"));
        }
        if !p.rot.is_finite() {
            return Err(format!("{r}: the rotation must be a number"));
        }
    }
    // Pads per part: (pad number, net), and every pad named once.
    let mut by_part: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
    let mut seen = BTreeMap::new();
    for (net, pads) in &spec.nets {
        if net.is_empty() {
            return Err("a net needs a name".into());
        }
        for p in pads {
            let (r, n) = p
                .split_once('.')
                .filter(|(r, n)| !r.is_empty() && !n.is_empty())
                .ok_or_else(|| format!("net {net}: {p:?} is not <ref>.<pad>"))?;
            if !spec.parts.iter().any(|q| q.reference == r) {
                return Err(format!("net {net}: no part {r}"));
            }
            if let Some(other) = seen.insert(p.as_str(), net.as_str()) {
                return Err(if other == net {
                    format!("net {net}: pad {p} is listed twice")
                } else {
                    format!("pad {p} is on two nets, {other} and {net}")
                });
            }
            by_part.entry(r).or_default().push((n, net));
        }
    }
    let empty = EMPTY_BOARD.replace("(paper \"A4\")", &format!("(paper \"{}\")", paper(w, h)));
    let mut b = kicad_pcb::read_board_str(&empty, name, None).map_err(|e| e.to_string())?;
    let nm = |v: f64| (v * MM).round() as i64;
    b.add_outline_rect([0, 0], [nm(w), nm(h)], nm(0.1))
        .map_err(|e| e.to_string())?;
    let mut built = Built {
        width_mm: w,
        height_mm: h,
        nets: spec
            .nets
            .iter()
            .filter(|(_, pads)| !pads.is_empty())
            .count(),
        ..Built::default()
    };
    for p in &spec.parts {
        let path = base.join(&p.footprint);
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let lib_id = p.lib_id.clone().unwrap_or_else(|| {
            Path::new(&p.footprint)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        let at = Placement {
            position: [nm(p.x_mm), nm(p.y_mm)],
            // A turn more or less is the same place; KiCad keeps angles in (-180, 180].
            rotation: p.rot.rem_euclid(360.0),
            back: p.side == Side::Back,
        };
        let nets = by_part
            .get(p.reference.as_str())
            .cloned()
            .unwrap_or_default();
        b.add_footprint(&lib_id, &text, &p.reference, at, &nets)
            .map_err(|e| format!("{}: {e}", p.reference))?;
        if let Some(v) = &p.value {
            b.set_property(&p.reference, "Value", v)
                .map_err(|e| format!("{}: {e}", p.reference))?;
        }
        built.parts += 1;
        built.pads_on_nets += nets.len();
    }
    Ok((b, built))
}
