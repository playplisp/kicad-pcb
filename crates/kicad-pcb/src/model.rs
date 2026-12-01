//! The typed board model, built from the lossless tree (`sexpr`).
//!
//! Every object remembers where it came from (`node`: its index in the parent list's `items`), so the
//! writer can patch the tree in place. Lengths are nanometres; angles are kept as degrees
//! (`f64`, as written) for geometry and turned into tenths of a degree for the dump.
//!
//! File versions: KiCad 6 to 10 (`version` 20210000 and later) are the target. KiCad 5 files (`module`,
//! net codes everywhere) are read on a best-effort basis.

use crate::dump::{FootprintAttr, LayerKind, Nm, PadKind, PadShape, Point, ViaKind};
use crate::sexpr::{Atom, Document, List};
use crate::{Error, Result};
use std::collections::BTreeMap;

/// A board: the lossless tree plus the typed view of it.
#[derive(Debug, Clone)]
pub struct Board {
    pub doc: Document,
    pub file_name: String,
    pub version: Option<i64>,
    pub generator: Option<String>,
    pub thickness: Nm,
    pub layers: Vec<LayerDef>,
    /// Board-wide rules: from the `.kicad_pro` next to the board when there is one, else KiCad's defaults.
    pub rules: RuleSet,
    /// KiCad's largest chord error when it turns arcs into segments (`.kicad_pro` `rules.max_error`).
    pub max_error: Nm,
    pub net_classes: Vec<NetClassDef>,
    /// Net name → net class name, for every net on the board.
    pub nets: BTreeMap<String, String>,
    pub footprints: Vec<Footprint>,
    pub tracks: Vec<Track>,
    pub arcs: Vec<TrackArc>,
    pub vias: Vec<Via>,
    pub zones: Vec<Zone>,
    pub graphics: Vec<Graphic>,
    /// Net code → name for files that still use codes (KiCad 9 and older). Empty for KiCad 10 files.
    pub(crate) net_codes: BTreeMap<i64, String>,
    /// Nets named by board drawings on copper. The model keeps no net on a `Graphic`, but these nets stay
    /// on the board while the drawing does, so a delete must not forget them.
    pub(crate) graphic_nets: std::collections::BTreeSet<String>,
    /// The `.kicad_pro` text the board was read with, so the writer reads the stored tree the same way.
    pub(crate) project: Option<String>,
    /// Whether an edit changed the project text (`crate::edit`).
    pub(crate) project_edited: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerDef {
    /// KiCad 10's layer id (files from KiCad 8 and older are renumbered, as KiCad does when it loads them).
    pub id: i32,
    pub name: String,
    pub kind: LayerKind,
    pub user_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSet {
    pub min_clearance: Nm,
    pub min_track_width: Nm,
    pub min_via_diameter: Nm,
    pub min_via_annular_width: Option<Nm>,
    pub min_through_drill: Nm,
    pub min_hole_clearance: Option<Nm>,
    pub min_copper_edge_clearance: Nm,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetClassDef {
    pub name: String,
    pub clearance: Nm,
    pub track_width: Nm,
    pub via_diameter: Nm,
    pub via_drill: Nm,
    pub diff_pair_width: Option<Nm>,
    pub diff_pair_gap: Option<Nm>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Footprint {
    pub node: Option<usize>,
    pub uuid: Option<String>,
    pub lib_id: String,
    pub reference: String,
    pub value: Option<String>,
    pub position: Point,
    pub rotation: f64,
    pub back: bool,
    pub locked: bool,
    pub attributes: Vec<FootprintAttr>,
    pub pads: Vec<Pad>,
    /// Footprint graphics, in the footprint's own frame (as stored).
    pub graphics: Vec<Graphic>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pad {
    pub node: Option<usize>,
    pub uuid: Option<String>,
    pub number: String,
    pub kind: PadKind,
    pub shape: PadShape,
    /// Position in the footprint's frame (as stored: before the footprint's rotation).
    pub local: Point,
    /// Absolute rotation in degrees (KiCad stores the pad's angle with the footprint's rotation included).
    pub rotation: f64,
    pub size: Point,
    pub drill: Option<PadDrill>,
    /// Layer names as written (may hold wildcards such as `*.Cu`).
    pub layers: Vec<String>,
    pub net: Option<String>,
    pub roundrect_ratio: Option<f64>,
    pub chamfer_ratio: Option<f64>,
    pub chamfer: Vec<String>,
    pub rect_delta: Option<Point>,
    /// Custom pads: the shape of the anchor (`rect` or `circle`) and the primitives, in the pad's frame.
    pub anchor: Option<PadShape>,
    pub primitives: Vec<Graphic>,
    /// Padstack overrides per copper layer (`mode` other than `normal`), keyed by layer name or `Inner`.
    pub padstack_mode: Option<String>,
    pub padstack: Vec<PadstackLayer>,
    pub offset: Option<Point>,
    pub remove_unused_layers: bool,
    /// With `remove_unused_layers`: keep copper on the outer layers anyway.
    pub keep_end_layers: bool,
    /// With `remove_unused_layers`: layers where a zone connects and the pad keeps its copper.
    pub zone_layers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PadstackLayer {
    pub layer: String,
    pub shape: Option<PadShape>,
    pub size: Option<Point>,
    pub offset: Option<Point>,
    pub roundrect_ratio: Option<f64>,
    pub chamfer_ratio: Option<f64>,
    pub chamfer: Vec<String>,
    pub rect_delta: Option<Point>,
    pub anchor: Option<PadShape>,
    pub primitives: Vec<Graphic>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PadDrill {
    pub oblong: bool,
    pub size: Point,
    pub offset: Option<Point>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub node: Option<usize>,
    pub uuid: Option<String>,
    pub start: Point,
    pub end: Point,
    pub width: Nm,
    pub layer: String,
    pub net: Option<String>,
    pub locked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackArc {
    pub node: Option<usize>,
    pub uuid: Option<String>,
    pub start: Point,
    pub mid: Point,
    pub end: Point,
    pub width: Nm,
    pub layer: String,
    pub net: Option<String>,
    pub locked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Via {
    pub node: Option<usize>,
    pub uuid: Option<String>,
    pub position: Point,
    pub diameter: Nm,
    pub drill: Nm,
    pub layers: [String; 2],
    pub kind: ViaKind,
    pub net: Option<String>,
    pub locked: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub node: Option<usize>,
    pub uuid: Option<String>,
    pub name: Option<String>,
    pub net: Option<String>,
    pub layers: Vec<String>,
    pub priority: i32,
    /// `(polygon ...)` outlines as stored: the first is the outline, the rest are holes.
    pub outlines: Vec<Vec<PtsItem>>,
    pub keepout: Option<KeepoutRules>,
    pub min_thickness: Option<Nm>,
    pub clearance: Option<Nm>,
    /// Filled polygons per layer, as stored.
    pub filled: BTreeMap<String, Vec<Vec<PtsItem>>>,
    /// A teardrop (KiCad 8+ `(attr (teardrop ...))`): it belongs to the via or track end it covers.
    pub teardrop: bool,
    /// Fill polygons stored as the centre line of a `min_thickness` stroke (KiCad 5 fills: files before
    /// 20250210 without `(filled_areas_thickness no)`). KiCad grows them by half the thickness at load.
    pub stroked_fill: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeepoutRules {
    pub tracks: Option<bool>,
    pub vias: Option<bool>,
    pub pads: Option<bool>,
    pub copper_pour: Option<bool>,
    pub footprints: Option<bool>,
}

/// One item of a `(pts ...)` list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PtsItem {
    Xy(Point),
    Arc {
        start: Point,
        mid: Point,
        end: Point,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Graphic {
    pub node: Option<usize>,
    pub uuid: Option<String>,
    /// The head as written: `gr_line`, `fp_poly`, `dimension`...
    pub head: String,
    pub layer: String,
    pub geom: Geom,
    pub width: Option<Nm>,
    pub filled: Option<bool>,
    pub text: Option<String>,
    /// A rectangle's corner radius (KiCad 10 `(radius r)`).
    pub radius: Option<Nm>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Geom {
    Line {
        start: Point,
        end: Point,
    },
    Arc {
        start: Point,
        mid: Point,
        end: Point,
    },
    Circle {
        center: Point,
        end: Point,
    },
    Rect {
        start: Point,
        end: Point,
    },
    Poly(Vec<PtsItem>),
    Bezier([Point; 4]),
    Text {
        at: Point,
    },
    /// Dimensions, images and anything else: kept for the writer, not interpreted.
    Other(Vec<Point>),
}

// ---------------------------------------------------------------- layer ids

/// File layer names (as KiCad still writes them) and KiCad 10's canonical names (`LayerName`, used in dumps).
const RENAMED: [(&str, &str); 10] = [
    ("F.Adhes", "F.Adhesive"),
    ("B.Adhes", "B.Adhesive"),
    ("F.SilkS", "F.Silkscreen"),
    ("B.SilkS", "B.Silkscreen"),
    ("Dwgs.User", "User.Drawings"),
    ("Cmts.User", "User.Comments"),
    ("Eco1.User", "User.Eco1"),
    ("Eco2.User", "User.Eco2"),
    ("F.CrtYd", "F.Courtyard"),
    ("B.CrtYd", "B.Courtyard"),
];

/// KiCad 10's canonical name of a layer, from either its file name or its canonical name.
pub fn canonical_layer(name: &str) -> String {
    RENAMED
        .iter()
        .find(|(f, _)| *f == name)
        .map_or(name, |(_, c)| c)
        .to_string()
}

/// The file name of a layer (the name KiCad writes in `.kicad_pcb`), from either name.
pub fn file_layer(name: &str) -> String {
    RENAMED
        .iter()
        .find(|(_, c)| *c == name)
        .map_or(name, |(f, _)| f)
        .to_string()
}

/// Whether a `(layers ...)` entry is a copper layer.
fn is_copper_entry(l: &List) -> bool {
    matches!(
        l.arg(1).map(|a| a.raw.as_str()),
        Some("signal" | "power" | "mixed" | "jumper")
    )
}

/// Each copper layer's KiCad 10 id and standard name, by its file name. KiCad's `parseLayers` ignores the
/// numbers in the file: the first copper entry is F.Cu, the last B.Cu, and one between keeps its standard
/// name's id, or else takes the id of inner layer `i` for list position `i`.
fn copper_by_position(table: &List) -> BTreeMap<String, (i32, String)> {
    let cu: Vec<String> = table
        .lists()
        .take_while(|l| is_copper_entry(l))
        .filter_map(|l| l.arg(0).map(Atom::text))
        .collect();
    let last = cu.len().saturating_sub(1);
    cu.iter()
        .enumerate()
        .map(|(i, name)| {
            let id = if i == last {
                2
            } else if i == 0 {
                0
            } else {
                layer_id(name).unwrap_or((i as i32 + 1) * 2)
            };
            let standard = match id {
                0 => "F.Cu".to_string(),
                2 => "B.Cu".to_string(),
                n => format!("In{}.Cu", (n - 2) / 2),
            };
            (name.clone(), (id, standard))
        })
        .collect()
}

/// The file's own names for copper layers, mapped to their standard names. Empty for almost every file.
fn custom_copper_names(root: &List) -> BTreeMap<String, String> {
    let Some(table) = root.child("layers") else {
        return BTreeMap::new();
    };
    copper_by_position(table)
        .into_iter()
        .filter(|(name, _)| layer_id(name).is_none())
        .map(|(name, (_, standard))| (name, standard))
        .collect()
}

/// Changes the layer names in every `(layer ..)` and `(layers ..)` list below `n`.
fn rename_layer_atoms(n: &mut crate::sexpr::Node, renames: &BTreeMap<String, String>) {
    let Some(l) = n.as_list_mut() else {
        return;
    };
    let is_layer_list = matches!(l.head(), Some("layer" | "layers"));
    for item in l.items.iter_mut().skip(1) {
        match item.as_list_mut() {
            Some(_) => rename_layer_atoms(item, renames),
            None if is_layer_list => {
                if let crate::sexpr::Kind::Atom(a) = &mut item.kind {
                    if let Some(to) = renames.get(&a.text()) {
                        *a = Atom::string(to);
                    }
                }
            }
            None => {}
        }
    }
}

/// KiCad 10's id for a layer name (file or canonical).
pub fn layer_id(name: &str) -> Option<i32> {
    let name = file_layer(name);
    let name = name.as_str();
    let fixed = [
        ("F.Cu", 0),
        ("F.Mask", 1),
        ("B.Cu", 2),
        ("B.Mask", 3),
        ("F.SilkS", 5),
        ("B.SilkS", 7),
        ("F.Adhes", 9),
        ("B.Adhes", 11),
        ("F.Paste", 13),
        ("B.Paste", 15),
        ("Dwgs.User", 17),
        ("Cmts.User", 19),
        ("Eco1.User", 21),
        ("Eco2.User", 23),
        ("Edge.Cuts", 25),
        ("Margin", 27),
        ("B.CrtYd", 29),
        ("F.CrtYd", 31),
        ("B.Fab", 33),
        ("F.Fab", 35),
        ("Rescue", 37),
    ];
    if let Some((_, id)) = fixed.iter().find(|(n, _)| *n == name) {
        return Some(*id);
    }
    if let Some(n) = name
        .strip_prefix("In")
        .and_then(|s| s.strip_suffix(".Cu"))
        .and_then(|s| s.parse::<i32>().ok())
    {
        return Some(2 * n + 2);
    }
    if let Some(n) = name
        .strip_prefix("User.")
        .and_then(|s| s.parse::<i32>().ok())
    {
        return Some(37 + 2 * n);
    }
    None
}

pub fn is_copper(name: &str) -> bool {
    name.ends_with(".Cu") && !name.starts_with('*')
}

// ---------------------------------------------------------------- defaults

/// KiCad's board-wide minimums when no project file says otherwise (`BOARD_DESIGN_SETTINGS`).
pub const DEFAULT_RULES: RuleSet = RuleSet {
    min_clearance: 0,
    min_track_width: 200_000,
    min_via_diameter: 500_000,
    min_via_annular_width: Some(100_000),
    min_through_drill: 300_000,
    min_hole_clearance: Some(250_000),
    min_copper_edge_clearance: 500_000,
};

/// KiCad's default chord error for arcs turned into segments (`ARC_HIGH_DEF`, 5 µm).
pub const DEFAULT_MAX_ERROR: Nm = 5_000;

/// KiCad's "Default" net class when no project file says otherwise. Provisional, as above.
pub fn default_net_class() -> NetClassDef {
    NetClassDef {
        name: "Default".into(),
        clearance: 200_000,
        track_width: 200_000,
        via_diameter: 600_000,
        via_drill: 300_000,
        diff_pair_width: Some(200_000),
        diff_pair_gap: Some(250_000),
    }
}

// ---------------------------------------------------------------- small readers

fn err(msg: impl Into<String>) -> Error {
    Error::Model(msg.into())
}

fn nm(a: Option<&Atom>, what: &str) -> Result<Nm> {
    a.and_then(Atom::as_nm)
        .ok_or_else(|| err(format!("{what}: expected a number")))
}

fn point(l: &List, what: &str) -> Result<Point> {
    Ok([nm(l.arg(0), what)?, nm(l.arg(1), what)?])
}

fn child_point(l: &List, head: &str) -> Result<Option<Point>> {
    l.child(head).map(|c| point(c, head)).transpose()
}

fn need_point(l: &List, head: &str, ctx: &str) -> Result<Point> {
    child_point(l, head)?.ok_or_else(|| err(format!("{ctx}: missing ({head})")))
}

fn child_nm(l: &List, head: &str) -> Result<Option<Nm>> {
    l.child(head).map(|c| nm(c.arg(0), head)).transpose()
}

fn child_f64(l: &List, head: &str) -> Option<f64> {
    l.child(head).and_then(|c| c.arg(0)).and_then(Atom::as_f64)
}

fn child_text(l: &List, head: &str) -> Option<String> {
    l.child(head).and_then(|c| c.arg(0)).map(Atom::text)
}

/// The object's uuid as KiCad reads it: a well-formed uuid as written (lower case), an 8-digit legacy
/// timestamp in KiCad's padded form, and `None` for anything else (KiCad gives those a random uuid).
fn uuid(l: &List) -> Option<String> {
    let s = child_text(l, "uuid").or_else(|| child_text(l, "tstamp"))?;
    let hex = |p: &str, n: usize| p.len() == n && p.bytes().all(|b| b.is_ascii_hexdigit());
    let parts: Vec<&str> = s.split('-').collect();
    if parts.len() == 5 && parts.iter().zip([8, 4, 4, 4, 12]).all(|(p, n)| hex(p, n)) {
        return Some(s.to_ascii_lowercase());
    }
    if hex(&s, 8) {
        return Some(format!(
            "00000000-0000-0000-0000-0000{}",
            s.to_ascii_lowercase()
        ));
    }
    None
}

/// `locked` as a bare flag (KiCad 6–8) or `(locked yes)` (KiCad 9+).
fn locked(l: &List) -> bool {
    l.has_flag("locked")
        || l.child("locked")
            .and_then(|c| c.arg(0))
            .is_some_and(|a| a.raw == "yes")
}

fn yes(l: &List, head: &str) -> Option<bool> {
    l.child(head).map(|c| {
        c.arg(0)
            .is_none_or(|a| matches!(a.raw.as_str(), "yes" | "true"))
    })
}

fn strings(l: &List) -> Vec<String> {
    l.args()
        .iter()
        .filter_map(|n| n.as_atom())
        .map(Atom::text)
        .collect()
}

/// A track's layer: `(layer "F.Cu")`, or the first of `(layers "F.Cu" "F.Mask")` (KiCad 10 tracks with a
/// solder mask opening).
fn copper_layer(l: &List) -> Option<String> {
    child_text(l, "layer").or_else(|| l.child("layers").and_then(|ls| ls.arg(0)).map(Atom::text))
}

/// `(at x y [angle])`: the point and the angle in degrees (0 when absent).
fn at(l: &List, ctx: &str) -> Result<(Point, f64)> {
    let a = l
        .child("at")
        .ok_or_else(|| err(format!("{ctx}: missing (at)")))?;
    Ok((
        point(a, "at")?,
        a.arg(2).and_then(Atom::as_f64).unwrap_or(0.0),
    ))
}

pub(crate) fn pts(l: &List) -> Result<Vec<PtsItem>> {
    let mut out = Vec::new();
    let Some(p) = l.child("pts") else {
        return Ok(out);
    };
    for c in p.lists() {
        match c.head() {
            Some("xy") => out.push(PtsItem::Xy(point(c, "xy")?)),
            Some("arc") => out.push(PtsItem::Arc {
                start: need_point(c, "start", "pts arc")?,
                mid: need_point(c, "mid", "pts arc")?,
                end: need_point(c, "end", "pts arc")?,
            }),
            _ => {}
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- building

struct Ctx {
    net_codes: BTreeMap<i64, String>,
    version: Option<i64>,
}

impl Ctx {
    /// `(net "name")` (KiCad 10), `(net code)` or `(net code "name")` (older).
    fn net(&self, l: &List) -> Option<String> {
        let n = l.child("net")?;
        let a0 = n.arg(0)?;
        let name = if a0.is_quoted() {
            legacy_overbar(self.version, a0.text())
        } else if let Some(a1) = n.arg(1) {
            legacy_overbar(self.version, a1.text())
        } else {
            self.net_codes.get(&a0.as_i64()?).cloned()?
        };
        (!name.is_empty()).then_some(name)
    }
}

/// KiCad's load-time replacement of the old text variables: `%V` → `${VALUE}`, then `%R` → `${REFERENCE}`
/// (every board and footprint text, every file version).
pub fn legacy_text_vars(s: &str) -> String {
    s.replace("%V", "${VALUE}").replace("%R", "${REFERENCE}")
}

/// Files older than version 20210606 wrote overbars as `~text~` (or ended by a space, `}` or `)`); KiCad
/// loads net names and texts in them as `~{text}`. `~~` is a literal tilde; a lone `~` is the old empty
/// string; `~{` means the text was converted already and is left alone.
pub fn legacy_overbar(version: Option<i64>, s: String) -> String {
    if version.unwrap_or(0) >= 20210606 || !s.contains('~') || s == "~" {
        return s;
    }
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() + 4);
    let mut over = false;
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '~' {
            match c.get(i + 1) {
                Some('~') if c.get(i + 2) == Some(&'{') => {
                    out.push_str("~~{}");
                    i += 1;
                    continue;
                }
                Some('~') => {
                    out.push('~');
                    i += 2;
                    continue;
                }
                Some('{') => return s,
                _ => {
                    out.push_str(if over { "}" } else { "~{" });
                    over = !over;
                    i += 1;
                    continue;
                }
            }
        }
        if over && matches!(ch, ' ' | '}' | ')') {
            out.push('}');
            over = false;
        }
        out.push(ch);
        i += 1;
    }
    if over {
        out.push('}');
    }
    out
}

/// Whether a zone's outline holds `p`, or has a vertex within `r` of it (how a teardrop sits on a via or a
/// track end).
pub fn zone_touches(z: &Zone, p: Point, r: Nm) -> bool {
    let Some(o) = z.outlines.first() else {
        return false;
    };
    let ring = crate::geom::pts_points(o);
    let q = crate::geom::fp(p);
    crate::geom::inside(q, &ring)
        || ring
            .iter()
            .any(|v| (v[0] - q[0]).hypot(v[1] - q[1]) <= r as f64 + 1.0)
}

impl Board {
    /// Delete via `i` with the teardrops on it.
    pub fn remove_via(&mut self, i: usize) -> Via {
        let v = self.vias.remove(i);
        self.zones
            .retain(|z| !(z.teardrop && zone_touches(z, v.position, v.diameter / 2)));
        self.forget_net_if_unused(v.net.as_deref());
        v
    }

    /// Delete track `i` with the teardrops on its ends.
    pub fn remove_track(&mut self, i: usize) -> Track {
        let t = self.tracks.remove(i);
        self.zones.retain(|z| {
            !(z.teardrop
                && [t.start, t.end]
                    .iter()
                    .any(|p| zone_touches(z, *p, t.width / 2)))
        });
        self.forget_net_if_unused(t.net.as_deref());
        t
    }

    /// KiCad 10 files have no net table: a net exists only while an item names it. After a delete, drop the
    /// net from `nets` when nothing names it any more, so the model says what a re-read of the written file
    /// (ours or KiCad's) will say. Files with a net table keep every declared net.
    fn forget_net_if_unused(&mut self, net: Option<&str>) {
        let Some(net) = net else { return };
        if !self.net_codes.is_empty() {
            return;
        }
        let n = Some(net);
        let used = self
            .footprints
            .iter()
            .flat_map(|f| &f.pads)
            .any(|p| p.net.as_deref() == n)
            || self.tracks.iter().any(|t| t.net.as_deref() == n)
            || self.arcs.iter().any(|t| t.net.as_deref() == n)
            || self.vias.iter().any(|t| t.net.as_deref() == n)
            || self.zones.iter().any(|z| z.net.as_deref() == n)
            || self.graphic_nets.contains(net);
        if !used {
            self.nets.remove(net);
        }
    }

    /// Build the model from a parsed `.kicad_pcb`. `project` is the `.kicad_pro` JSON text, if there is one.
    pub fn from_doc(doc: Document, file_name: &str, project: Option<&str>) -> Result<Board> {
        // Old files may give copper layers their own names (`(0 Top signal)`). KiCad keeps the layer's
        // standard name and shows the file's as the user name, so the model reads a copy of the tree with
        // the items' layer names changed to the standard ones; the board keeps the tree as written.
        let renames = doc.root().map(custom_copper_names).unwrap_or_default();
        if renames.is_empty() {
            return Self::read(doc, file_name, project);
        }
        let mut renamed = doc.clone();
        for n in &mut renamed.nodes {
            rename_layer_atoms(n, &renames);
        }
        let mut board = Self::read(renamed, file_name, project)?;
        board.doc = doc;
        Ok(board)
    }

    fn read(doc: Document, file_name: &str, project: Option<&str>) -> Result<Board> {
        let root = doc.root().ok_or_else(|| err("no top-level list"))?;
        if root.head() != Some("kicad_pcb") {
            return Err(err(format!(
                "top-level list is ({}), not (kicad_pcb)",
                root.head().unwrap_or("?")
            )));
        }
        let version = root
            .child("version")
            .and_then(|v| v.arg(0))
            .and_then(Atom::as_i64);
        let generator = child_text(root, "generator");
        let thickness = match root.child("general") {
            Some(g) => child_nm(g, "thickness")?.unwrap_or(1_600_000),
            None => 1_600_000,
        };

        let mut layers = Vec::new();
        let copper = root
            .child("layers")
            .map(copper_by_position)
            .unwrap_or_default();
        if let Some(ls) = root.child("layers") {
            for l in ls.lists() {
                let name = l
                    .arg(0)
                    .map(Atom::text)
                    .ok_or_else(|| err("layer without a name"))?;
                let kind = match l.arg(1).map(|a| a.raw.as_str()) {
                    Some("signal") => LayerKind::Signal,
                    Some("power") => LayerKind::Power,
                    Some("mixed") => LayerKind::Mixed,
                    Some("jumper") => LayerKind::Jumper,
                    _ => LayerKind::User,
                };
                let number = l.head().and_then(|h| h.parse().ok());
                // `hide` after the type is a flag in old files, not a user name.
                let mut user_name = l
                    .arg(2)
                    .filter(|a| a.is_quoted() || a.raw != "hide")
                    .map(Atom::text);
                let (id, name) = match (layer_id(&name), copper.get(&name)) {
                    (Some(id), _) => (id, name),
                    (None, Some((id, standard))) => {
                        user_name = Some(name);
                        (*id, standard.clone())
                    }
                    (None, None) => (number.unwrap_or(-1), name),
                };
                layers.push(LayerDef {
                    id,
                    name,
                    kind,
                    user_name,
                });
            }
        }
        layers.sort_by_key(|l| l.id);

        let mut net_codes = BTreeMap::new();
        for n in root.children("net") {
            if let (Some(code), Some(name)) = (n.arg(0).and_then(Atom::as_i64), n.arg(1)) {
                net_codes.insert(code, legacy_overbar(version, name.text()));
            }
        }
        let ctx = Ctx { net_codes, version };

        let mut board = Board {
            file_name: file_name.to_string(),
            version,
            generator,
            thickness,
            layers,
            rules: DEFAULT_RULES,
            max_error: DEFAULT_MAX_ERROR,
            net_classes: Vec::new(),
            nets: BTreeMap::new(),
            footprints: Vec::new(),
            tracks: Vec::new(),
            arcs: Vec::new(),
            vias: Vec::new(),
            zones: Vec::new(),
            graphics: Vec::new(),
            net_codes: BTreeMap::new(),
            graphic_nets: Default::default(),
            project: project.map(String::from),
            project_edited: false,
            doc: Document {
                nodes: Vec::new(),
                trailing: String::new().into(),
            },
        };

        let mut graphic_nets = Vec::new();
        for (i, node) in root.items.iter().enumerate() {
            let Some(l) = node.as_list() else { continue };
            match l.head() {
                Some("footprint" | "module") => board.footprints.push(footprint(l, Some(i), &ctx)?),
                Some("segment") => board.tracks.push(Track {
                    node: Some(i),
                    uuid: uuid(l),
                    start: need_point(l, "start", "segment")?,
                    end: need_point(l, "end", "segment")?,
                    width: child_nm(l, "width")?.ok_or_else(|| err("segment: missing (width)"))?,
                    layer: copper_layer(l).ok_or_else(|| err("segment: missing (layer)"))?,
                    net: ctx.net(l),
                    locked: locked(l),
                }),
                Some("arc") => board.arcs.push(TrackArc {
                    node: Some(i),
                    uuid: uuid(l),
                    start: need_point(l, "start", "arc")?,
                    mid: need_point(l, "mid", "arc")?,
                    end: need_point(l, "end", "arc")?,
                    width: child_nm(l, "width")?.ok_or_else(|| err("arc: missing (width)"))?,
                    layer: copper_layer(l).ok_or_else(|| err("arc: missing (layer)"))?,
                    net: ctx.net(l),
                    locked: locked(l),
                }),
                Some("via") => board.vias.push(via(l, Some(i), &ctx)?),
                Some("zone") => board.zones.push(zone(l, Some(i), &ctx)?),
                Some(h) if is_board_graphic(h) => {
                    // A drawing on copper may belong to a net; KiCad lists that net.
                    graphic_nets.extend(ctx.net(l));
                    board.graphics.push(graphic(l, Some(i))?)
                }
                _ => {}
            }
        }

        // Nets: the declared table (old files) plus every net an object names (KiCad 10 has no table).
        let mut names: Vec<String> = ctx
            .net_codes
            .values()
            .filter(|n| !n.is_empty())
            .cloned()
            .collect();
        for f in &board.footprints {
            names.extend(f.pads.iter().filter_map(|p| p.net.clone()));
        }
        names.extend(board.tracks.iter().filter_map(|t| t.net.clone()));
        names.extend(board.arcs.iter().filter_map(|t| t.net.clone()));
        names.extend(board.vias.iter().filter_map(|t| t.net.clone()));
        names.extend(board.zones.iter().filter_map(|t| t.net.clone()));
        board.graphic_nets = graphic_nets.iter().cloned().collect();
        names.extend(graphic_nets);

        // A board that still holds KiCad 5 `(net_class ...)` blocks starts Default from KiCad's built-in values,
        // diff pair included, before the project file overrides what it sets.
        let legacy_classes = root.children("net_class").next().is_some();
        let project = project
            .map(|p| Project::parse(p, legacy_classes))
            .transpose()?
            .unwrap_or_default();
        let (legacy_rules, legacy_error) = legacy_setup(root)?;
        board.rules = project.rules.clone().unwrap_or(legacy_rules);
        board.max_error = project
            .max_error
            .or(legacy_error)
            .unwrap_or(DEFAULT_MAX_ERROR);
        board.net_classes = if project.classes.is_empty() {
            legacy_net_classes(root)?
        } else {
            project.classes.clone()
        };
        if !board.net_classes.iter().any(|c| c.name == "Default") {
            board.net_classes.push(default_net_class());
        }
        board.net_classes.sort_by(|a, b| a.name.cmp(&b.name));
        let legacy_assign: BTreeMap<String, String> = legacy_assignments(root)
            .into_iter()
            .map(|(n, c)| (legacy_overbar(version, n), c))
            .collect();
        for n in names {
            let class = project
                .class_of(&n)
                .or_else(|| legacy_assign.get(&n).cloned())
                .unwrap_or_else(|| "Default".into());
            board.nets.insert(n, class);
        }
        // Vias with no stored drill take their net class's (the first class of a composite name), else Default's.
        for v in board.vias.iter_mut().filter(|v| v.drill == 0) {
            let class = v
                .net
                .as_ref()
                .and_then(|n| board.nets.get(n))
                .and_then(|c| c.split(',').next())
                .unwrap_or("Default");
            let def = |name: &str| {
                board
                    .net_classes
                    .iter()
                    .find(|c| c.name == name)
                    .map(|c| c.via_drill)
            };
            if let Some(d) = def(class).or_else(|| def("Default")) {
                v.drill = d;
            }
        }
        // Text as KiCad holds it after loading (`pcb_io_kicad_sexpr_parser`): `%V`/`%R` in every text become
        // `${VALUE}`/`${REFERENCE}`, and files older than 20210606 get the new overbar notation.
        let fix_text = |g: &mut Graphic| {
            if let Some(t) = g.text.take() {
                let t = if matches!(g.head.as_str(), "gr_text" | "fp_text") {
                    legacy_text_vars(&t)
                } else {
                    t
                };
                g.text = Some(legacy_overbar(version, t));
            }
        };
        board.graphics.iter_mut().for_each(fix_text);
        board
            .footprints
            .iter_mut()
            .flat_map(|f| f.graphics.iter_mut())
            .for_each(fix_text);
        board.net_codes = ctx.net_codes;
        board.doc = doc;
        Ok(board)
    }
}

fn is_board_graphic(h: &str) -> bool {
    matches!(
        h,
        "gr_line"
            | "gr_arc"
            | "gr_circle"
            | "gr_rect"
            | "gr_poly"
            | "gr_curve"
            | "gr_bbox"
            | "gr_text"
            | "gr_text_box"
            | "dimension"
            | "image"
    )
}

fn footprint(l: &List, node: Option<usize>, ctx: &Ctx) -> Result<Footprint> {
    let lib_id = l
        .arg(0)
        .map(Atom::text)
        .ok_or_else(|| err("footprint without a library id"))?;
    // KiCad 10.x: `(transform (translate x y) (rotate a) (scale sx sy))` in place of `(at x y a)`.
    let (position, rotation) = match l.child("transform") {
        Some(t) if l.child("at").is_none() => (
            need_point(t, "translate", &lib_id)?,
            t.child("rotate")
                .and_then(|r| r.arg(0))
                .and_then(Atom::as_f64)
                .unwrap_or(0.0),
        ),
        _ => at(l, &lib_id)?,
    };
    let layer = child_text(l, "layer").unwrap_or_else(|| "F.Cu".into());
    let mut reference = None;
    let mut value = None;
    for p in l.children("property") {
        match p.arg(0).map(Atom::text).as_deref() {
            Some("Reference") => reference = p.arg(1).map(Atom::text),
            Some("Value") => value = p.arg(1).map(Atom::text),
            _ => {}
        }
    }
    for t in l.children("fp_text") {
        match t.arg(0).map(|a| a.raw.as_str()) {
            Some("reference") if reference.is_none() => reference = t.arg(1).map(Atom::text),
            Some("value") if value.is_none() => value = t.arg(1).map(Atom::text),
            _ => {}
        }
    }
    let mut attributes = Vec::new();
    if let Some(a) = l.child("attr") {
        for s in a.args().iter().filter_map(|n| n.as_atom()) {
            let v = match s.raw.as_str() {
                "smd" => FootprintAttr::Smd,
                "through_hole" => FootprintAttr::ThroughHole,
                "board_only" => FootprintAttr::BoardOnly,
                "exclude_from_pos_files" => FootprintAttr::ExcludeFromPosFiles,
                "exclude_from_bom" => FootprintAttr::ExcludeFromBom,
                "dnp" => FootprintAttr::Dnp,
                _ => continue,
            };
            attributes.push(v);
        }
    }
    for (head, attr) in [
        ("dnp", FootprintAttr::Dnp),
        ("exclude_from_bom", FootprintAttr::ExcludeFromBom),
        ("exclude_from_pos_files", FootprintAttr::ExcludeFromPosFiles),
        ("board_only", FootprintAttr::BoardOnly),
    ] {
        if yes(l, head) == Some(true) {
            attributes.push(attr);
        }
    }
    let mut pads = Vec::new();
    let mut graphics = Vec::new();
    for (i, n) in l.items.iter().enumerate() {
        let Some(c) = n.as_list() else { continue };
        match c.head() {
            Some("pad") => pads.push(pad(c, Some(i), ctx)?),
            Some(h) if h.starts_with("fp_") => graphics.push(graphic(c, Some(i))?),
            Some("dimension") => graphics.push(graphic(c, Some(i))?),
            _ => {}
        }
    }
    // Files from before KiCad 6's footprint attributes (version 20200826): `attr virtual` means out of the BOM
    // and position files, and a footprint with no attribute at all loads as through-hole
    // (`PCB_IO_KICAD_SEXPR_PARSER::parseFOOTPRINT_unchecked`), whatever its pads.
    if ctx.version.is_some_and(|v| v < 20200826) {
        if l.child("attr").is_some_and(|a| a.has_flag("virtual")) {
            attributes.extend([
                FootprintAttr::ExcludeFromPosFiles,
                FootprintAttr::ExcludeFromBom,
            ]);
        }
        if attributes.is_empty() {
            attributes.push(FootprintAttr::ThroughHole);
        }
    }
    attributes.sort();
    attributes.dedup();
    Ok(Footprint {
        node,
        uuid: uuid(l),
        reference: reference.unwrap_or_default(),
        value,
        lib_id,
        position,
        rotation,
        back: layer == "B.Cu",
        locked: locked(l),
        attributes,
        pads,
        graphics,
    })
}

fn pad_shape(s: &str) -> Option<PadShape> {
    Some(match s {
        "circle" => PadShape::Circle,
        "rect" => PadShape::Rect,
        "oval" => PadShape::Oval,
        "trapezoid" => PadShape::Trapezoid,
        "roundrect" => PadShape::Roundrect,
        "chamfered_rect" => PadShape::ChamferedRect,
        "custom" => PadShape::Custom,
        _ => return None,
    })
}

/// KiCad's reader makes a `roundrect` with chamfered corners a `chamfered_rect`.
fn chamfered(shape: PadShape, corners: &[String]) -> PadShape {
    if shape == PadShape::Roundrect && !corners.is_empty() {
        PadShape::ChamferedRect
    } else {
        shape
    }
}

fn chamfer_corners(l: &List) -> Vec<String> {
    l.child("chamfer").map(strings).unwrap_or_default()
}

fn primitives(l: &List) -> Result<Vec<Graphic>> {
    match l.child("primitives") {
        Some(p) => p.lists().map(|g| graphic(g, None)).collect(),
        None => Ok(Vec::new()),
    }
}

fn anchor(l: &List) -> Option<PadShape> {
    l.child("options")
        .and_then(|o| o.child("anchor"))
        .and_then(|a| a.arg(0))
        .and_then(|a| pad_shape(&a.raw))
}

fn pad(l: &List, node: Option<usize>, ctx: &Ctx) -> Result<Pad> {
    let number = l.arg(0).map(Atom::text).unwrap_or_default();
    let ctxs = format!("pad {number}");
    let kind = match l.arg(1).map(|a| a.raw.as_str()) {
        Some("smd") => PadKind::Smd,
        Some("thru_hole") => PadKind::ThruHole,
        Some("np_thru_hole") => PadKind::NpThruHole,
        Some("connect") => PadKind::Connect,
        other => return Err(err(format!("{ctxs}: unknown kind {other:?}"))),
    };
    let shape = l
        .arg(2)
        .and_then(|a| pad_shape(&a.raw))
        .ok_or_else(|| err(format!("{ctxs}: unknown shape {:?}", l.arg(2))))?;
    let shape = chamfered(shape, &chamfer_corners(l));
    let (local, rotation) = at(l, &ctxs)?;
    let mut size = need_point(l, "size", &ctxs)?;
    // KiCad's reader: "Invalid zero-sized pad pinned to 1µm".
    if size[0] <= 0 || size[1] <= 0 {
        size = [1_000, 1_000];
    }
    let drill = match l.child("drill") {
        None => None,
        Some(d) => {
            let args: Vec<&Atom> = d.args().iter().filter_map(|n| n.as_atom()).collect();
            let oblong = args.first().is_some_and(|a| a.raw == "oval");
            let nums: Vec<Nm> = args.iter().filter_map(|a| a.as_nm()).collect();
            let size = match nums.as_slice() {
                [] => [0, 0],
                [d] => [*d, *d],
                [w, h, ..] => [*w, *h],
            };
            let offset = child_point(d, "offset")?;
            Some(PadDrill {
                oblong,
                size,
                offset,
            })
        }
    };
    let mut padstack = Vec::new();
    let mut padstack_mode = None;
    if let Some(ps) = l.child("padstack") {
        padstack_mode = child_text(ps, "mode");
        for ly in ps.children("layer") {
            padstack.push(PadstackLayer {
                layer: ly.arg(0).map(Atom::text).unwrap_or_default(),
                shape: ly
                    .child("shape")
                    .and_then(|s| s.arg(0))
                    .and_then(|a| pad_shape(&a.raw))
                    .map(|s| chamfered(s, &chamfer_corners(ly))),
                size: child_point(ly, "size")?,
                offset: child_point(ly, "offset")?,
                roundrect_ratio: child_f64(ly, "roundrect_rratio"),
                chamfer_ratio: child_f64(ly, "chamfer_ratio"),
                chamfer: chamfer_corners(ly),
                rect_delta: child_point(ly, "rect_delta")?,
                anchor: anchor(ly),
                primitives: primitives(ly)?,
            });
        }
    }
    Ok(Pad {
        node,
        uuid: uuid(l),
        number,
        kind,
        shape,
        local,
        rotation,
        size,
        drill,
        layers: l.child("layers").map(strings).unwrap_or_default(),
        net: ctx.net(l),
        roundrect_ratio: child_f64(l, "roundrect_rratio"),
        chamfer_ratio: child_f64(l, "chamfer_ratio"),
        chamfer: chamfer_corners(l),
        rect_delta: child_point(l, "rect_delta")?,
        anchor: anchor(l),
        primitives: primitives(l)?,
        padstack_mode,
        padstack,
        offset: l
            .child("drill")
            .map(|d| child_point(d, "offset"))
            .transpose()?
            .flatten(),
        remove_unused_layers: yes(l, "remove_unused_layers") == Some(true),
        keep_end_layers: yes(l, "keep_end_layers") == Some(true),
        zone_layers: l
            .child("zone_layer_connections")
            .map(strings)
            .unwrap_or_default(),
    })
}

fn via(l: &List, node: Option<usize>, ctx: &Ctx) -> Result<Via> {
    let kind = if l.has_flag("micro")
        || l.child("type")
            .and_then(|t| t.arg(0))
            .is_some_and(|a| a.raw == "micro")
    {
        ViaKind::Micro
    } else if l.has_flag("blind")
        || l.has_flag("buried")
        || l.child("type")
            .and_then(|t| t.arg(0))
            .is_some_and(|a| matches!(a.raw.as_str(), "blind" | "buried"))
    {
        ViaKind::BlindBuried
    } else {
        ViaKind::Through
    };
    let ls = l.child("layers").map(strings).unwrap_or_default();
    let layers = match ls.as_slice() {
        [a, b, ..] => [a.clone(), b.clone()],
        _ => ["F.Cu".into(), "B.Cu".into()],
    };
    Ok(Via {
        node,
        uuid: uuid(l),
        position: at(l, "via")?.0,
        diameter: child_nm(l, "size")?.ok_or_else(|| err("via: missing (size)"))?,
        // KiCad 4–5 leave out the drill when the via uses its net class's; 0 here, filled in once classes are
        // known (`Board::from_doc`).
        drill: child_nm(l, "drill")?.unwrap_or(0),
        layers,
        kind,
        net: ctx.net(l),
        locked: locked(l),
    })
}

fn allowed(l: &List, head: &str) -> Option<bool> {
    l.child(head)
        .and_then(|c| c.arg(0))
        .map(|a| a.raw == "not_allowed")
}

fn zone(l: &List, node: Option<usize>, ctx: &Ctx) -> Result<Zone> {
    let mut layers = match l.child("layers") {
        Some(ls) => strings(ls),
        None => child_text(l, "layer").into_iter().collect(),
    };
    layers.sort_by_key(|n| layer_id(n).unwrap_or(i32::MAX));
    let keepout = l.child("keepout").map(|k| KeepoutRules {
        tracks: allowed(k, "tracks"),
        vias: allowed(k, "vias"),
        pads: allowed(k, "pads"),
        copper_pour: allowed(k, "copperpour"),
        footprints: allowed(k, "footprints"),
    });
    // A placement area (KiCad 9+) is a rule area too; without a keepout block it has KiCad's defaults.
    let keepout = keepout.or_else(|| {
        l.child("placement").map(|_| KeepoutRules {
            tracks: Some(true),
            vias: Some(true),
            pads: Some(true),
            copper_pour: Some(false),
            footprints: Some(false),
        })
    });
    let mut outlines = Vec::new();
    for p in l.children("polygon") {
        outlines.push(pts(p)?);
    }
    let mut filled: BTreeMap<String, Vec<Vec<PtsItem>>> = BTreeMap::new();
    for f in l.children("filled_polygon") {
        let layer = child_text(f, "layer")
            .or_else(|| layers.first().cloned())
            .unwrap_or_default();
        filled.entry(layer).or_default().push(pts(f)?);
    }
    // Net: `(net "name")`, `(net code)` with `(net_name "name")`.
    let net = child_text(l, "net_name")
        .filter(|s| !s.is_empty())
        .map(|s| legacy_overbar(ctx.version, s))
        .or_else(|| ctx.net(l));
    let rule_area = keepout.is_some();
    Ok(Zone {
        node,
        uuid: uuid(l),
        name: child_text(l, "name"),
        net,
        layers,
        priority: l
            .child("priority")
            .and_then(|p| p.arg(0))
            .and_then(Atom::as_i64)
            .unwrap_or(0) as i32,
        outlines,
        keepout,
        min_thickness: child_nm(l, "min_thickness")?,
        clearance: l
            .child("connect_pads")
            .map(|c| child_nm(c, "clearance"))
            .transpose()?
            .flatten(),
        filled,
        teardrop: l
            .child("attr")
            .is_some_and(|a| a.child("teardrop").is_some()),
        stroked_fill: ctx.version.is_some_and(|v| v < 20250210)
            && yes(l, "filled_areas_thickness") != Some(false)
            && !rule_area,
    })
}

/// Old arcs (KiCad 5 and early 6): `(start center) (end arc_start) (angle degrees)`.
fn legacy_arc(center: Point, start: Point, angle: f64) -> (Point, Point) {
    let rot = |deg: f64| -> Point {
        // KiCad's RotatePoint with y down: a positive angle turns clockwise on screen.
        let (s, c) = (-deg).to_radians().sin_cos();
        let (dx, dy) = ((start[0] - center[0]) as f64, (start[1] - center[1]) as f64);
        let x = dx * c - dy * s;
        let y = dx * s + dy * c;
        [center[0] + x.round() as i64, center[1] + y.round() as i64]
    };
    (rot(-angle / 2.0), rot(-angle))
}

pub(crate) fn graphic(l: &List, node: Option<usize>) -> Result<Graphic> {
    let head = l.head().unwrap_or_default().to_string();
    let kind = head
        .trim_start_matches("gr_")
        .trim_start_matches("fp_")
        .to_string();
    let width = match l.child("stroke") {
        Some(s) => child_nm(s, "width")?,
        None => child_nm(l, "width")?,
    };
    let filled = l
        .child("fill")
        .and_then(|f| f.arg(0))
        .map(|a| matches!(a.raw.as_str(), "solid" | "yes"));
    let geom = match kind.as_str() {
        "line" => Geom::Line {
            start: need_point(l, "start", &head)?,
            end: need_point(l, "end", &head)?,
        },
        "arc" => {
            if let Some(mid) = child_point(l, "mid")? {
                Geom::Arc {
                    start: need_point(l, "start", &head)?,
                    mid,
                    end: need_point(l, "end", &head)?,
                }
            } else {
                let center = need_point(l, "start", &head)?;
                let start = need_point(l, "end", &head)?;
                let angle = child_f64(l, "angle").unwrap_or(0.0);
                let (mid, end) = legacy_arc(center, start, angle);
                // `SetArcAngleAndEnd(angle, true)`: a negative angle swaps the start and the end.
                if angle < 0.0 {
                    Geom::Arc {
                        start: end,
                        mid,
                        end: start,
                    }
                } else {
                    Geom::Arc { start, mid, end }
                }
            }
        }
        "circle" => Geom::Circle {
            center: need_point(l, "center", &head).or_else(|_| need_point(l, "start", &head))?,
            end: need_point(l, "end", &head)?,
        },
        "rect" => Geom::Rect {
            start: need_point(l, "start", &head)?,
            end: need_point(l, "end", &head)?,
        },
        "poly" => Geom::Poly(pts(l)?),
        "curve" => {
            let p = pts(l)?;
            let xy: Vec<Point> = p
                .iter()
                .filter_map(|i| match i {
                    PtsItem::Xy(p) => Some(*p),
                    _ => None,
                })
                .collect();
            match xy.as_slice() {
                [a, b, c, d] => Geom::Bezier([*a, *b, *c, *d]),
                _ => Geom::Other(xy),
            }
        }
        // A text box: its corners (KiCad 7.0.x early files store the four corners in `(pts)`; the first and third).
        "text_box" => match (child_point(l, "start")?, child_point(l, "end")?) {
            (Some(start), Some(end)) => Geom::Rect { start, end },
            _ => {
                let p: Vec<Point> = pts(l)?
                    .iter()
                    .filter_map(|i| {
                        if let PtsItem::Xy(p) = i {
                            Some(*p)
                        } else {
                            None
                        }
                    })
                    .collect();
                match p.as_slice() {
                    [a, _, c, ..] => Geom::Rect { start: *a, end: *c },
                    _ => Geom::Other(p),
                }
            }
        },
        "image" => Geom::Text {
            at: need_point(l, "at", &head)?,
        },
        "text" => match l.child("at") {
            Some(a) => Geom::Text {
                at: point(a, "at")?,
            },
            None => Geom::Other(
                pts(l)?
                    .iter()
                    .filter_map(|i| match i {
                        PtsItem::Xy(p) => Some(*p),
                        _ => None,
                    })
                    .collect(),
            ),
        },
        // KiCad 5 dimensions: the measured points are the first points of `(feature1 (pts ..))` and
        // `(feature2 (pts ..))`.
        _ if l.child("pts").is_none() && l.child("feature1").is_some() => {
            let first = |h: &str| -> Result<Option<Point>> {
                Ok(match l.child(h) {
                    Some(f) => pts(f)?.into_iter().find_map(|i| match i {
                        PtsItem::Xy(p) => Some(p),
                        _ => None,
                    }),
                    None => None,
                })
            };
            Geom::Other(
                [first("feature1")?, first("feature2")?]
                    .into_iter()
                    .flatten()
                    .collect(),
            )
        }
        // Dimensions (KiCad 6+): the measured points in `(pts)`.
        _ => Geom::Other(
            pts(l)?
                .iter()
                .filter_map(|i| match i {
                    PtsItem::Xy(p) => Some(*p),
                    _ => None,
                })
                .collect(),
        ),
    };
    let text = match kind.as_str() {
        // `(gr_text [locked] "text" ...)`, `(fp_text reference|value|user [locked] "text" ...)`; KiCad 5 files
        // may leave the text unquoted.
        "text" => {
            let skip = usize::from(head == "fp_text");
            l.args()
                .iter()
                .filter_map(|n| n.as_atom())
                .skip(skip)
                .find(|a| a.is_quoted() || a.raw != "locked")
                .map(Atom::text)
        }
        "text_box" => l.arg(0).filter(|a| a.is_quoted()).map(Atom::text),
        "dimension" => dimension_text(l, &geom),
        _ => None,
    };
    let layer = match l.child("layer") {
        Some(ly) => ly.arg(0).map(Atom::text).unwrap_or_default(),
        None => l
            .child("layers")
            .and_then(|ls| ls.arg(0))
            .map(Atom::text)
            .unwrap_or_default(),
    };
    let radius = child_nm(l, "radius")?.filter(|r| *r > 0);
    Ok(Graphic {
        node,
        uuid: uuid(l),
        head,
        layer,
        geom,
        width,
        filled,
        text,
        radius,
    })
}

/// A dimension's text as KiCad shows it after loading: KiCad recomputes it from the measurement and the
/// `(format)` block (`PCB_DIMENSION_BASE::updateText`), unless the dimension overrides its value. Leaders
/// and centre marks keep the text they store.
fn dimension_text(l: &List, geom: &Geom) -> Option<String> {
    // Every dimension has a text in KiCad, empty for a centre mark.
    let stored = Some(
        l.child("gr_text")
            .and_then(|t| t.arg(0))
            .map(Atom::text)
            .unwrap_or_default(),
    );
    let kind = child_text(l, "type").unwrap_or_default();
    // A KiCad 4/5 dimension (`(width ..)`, no type) is an aligned one whose units come from its text
    // (`FetchUnitsFromString`, mm when the text names none); KiCad then writes its text afresh with the default
    // format: four decimals and the bare units suffix.
    if l.child("type").is_none() && l.child("width").is_some() {
        let (Some(text), Geom::Other(p)) = (&stored, geom) else {
            return stored;
        };
        if p.len() < 2 {
            return stored;
        }
        let units = text.trim_start_matches(|c: char| c.is_ascii_digit() || ".,-+".contains(c));
        let units: String = units
            .trim_start()
            .chars()
            .take(2)
            .collect::<String>()
            .to_lowercase();
        let (scale, name) = match units.as_str() {
            "mi" | "th" => (25_400.0, "mils"),
            "in" | "\"" => (25_400_000.0, "in"),
            _ => (1_000_000.0, "mm"),
        };
        let d = ((p[1][0] - p[0][0]) as f64)
            .hypot((p[1][1] - p[0][1]) as f64)
            .round();
        return Some(format!("{:.4} {name}", d / scale));
    }
    let Some(f) = l.child("format") else {
        return stored;
    };
    // Units: 0 inch, 1 mils, 2 mm, 3 automatic (the board's user units; mm when loaded by a script).
    let units = f
        .child("units")
        .and_then(|u| u.arg(0))
        .and_then(Atom::as_i64)
        .unwrap_or(3);
    let name = match units {
        0 => "in",
        1 => "mils",
        _ => "mm",
    };
    // A leader shows its override text (empty when the file has none: KiCad's leader starts with the
    // override on and an empty value) and no units suffix by default.
    if kind == "leader" {
        let value = f
            .child("override_value")
            .and_then(|o| o.arg(0))
            .map(Atom::text)
            .unwrap_or_default();
        return Some(format_dimension(f, value, name, 0));
    }
    let pts: &[Point] = match geom {
        Geom::Other(p) if p.len() >= 2 => p,
        _ => return stored,
    };
    let (dx, dy) = (
        (pts[1][0] - pts[0][0]) as f64,
        (pts[1][1] - pts[0][1]) as f64,
    );
    let measured = match kind.as_str() {
        "aligned" | "radial" => dx.hypot(dy).round(),
        "orthogonal" => match l
            .child("orientation")
            .and_then(|o| o.arg(0))
            .and_then(Atom::as_i64)
        {
            Some(1) => dy.abs(),
            _ => dx.abs(),
        },
        _ => return stored,
    };
    let value = measured
        / match units {
            0 => 25_400_000.0,
            1 => 25_400.0,
            _ => 1_000_000.0,
        };
    let override_value = f
        .child("override_value")
        .and_then(|o| o.arg(0))
        .map(Atom::text);
    let text = match override_value {
        Some(v) => v,
        None => {
            let mut precision = f
                .child("precision")
                .and_then(|p| p.arg(0))
                .and_then(Atom::as_i64)
                .unwrap_or(4);
            if precision >= 6 {
                precision = match units {
                    0 => precision - 4,
                    1 => (precision - 7).max(0),
                    _ => precision - 5,
                };
            }
            let mut t = format!("{value:.*}", precision.max(0) as usize);
            if yes(f, "suppress_zeroes") == Some(true) || f.has_flag("suppress_zeroes") {
                while t.contains('.') && t.ends_with('0') {
                    t.pop();
                }
                if t.ends_with('.') {
                    t.pop();
                }
            }
            t
        }
    };
    Some(format_dimension(f, text, name, 1))
}

/// Adds the units suffix (`units_format`, `default_format` when the file has none) and the prefix and suffix.
fn format_dimension(f: &List, mut text: String, units: &str, default_format: i64) -> String {
    match f
        .child("units_format")
        .and_then(|u| u.arg(0))
        .and_then(Atom::as_i64)
        .unwrap_or(default_format)
    {
        0 => {}
        2 => text.push_str(&format!(" ({units})")),
        _ => text.push_str(&format!(" {units}")),
    }
    let prefix = child_text(f, "prefix").unwrap_or_default();
    let suffix = child_text(f, "suffix").unwrap_or_default();
    format!("{prefix}{text}{suffix}")
}

// ---------------------------------------------------------------- net classes

/// `(net_class "name" "description" (clearance ..) (trace_width ..) (via_dia ..) (via_drill ..) (add_net "x"))`,
/// stored in boards written by KiCad 5.
fn legacy_net_classes(root: &List) -> Result<Vec<NetClassDef>> {
    let mut out = Vec::new();
    let read = |c: &List, d: &NetClassDef| -> Result<NetClassDef> {
        Ok(NetClassDef {
            name: c.arg(0).map(Atom::text).unwrap_or_default(),
            clearance: child_nm(c, "clearance")?.unwrap_or(d.clearance),
            track_width: child_nm(c, "trace_width")?.unwrap_or(d.track_width),
            via_diameter: child_nm(c, "via_dia")?.unwrap_or(d.via_diameter),
            via_drill: child_nm(c, "via_drill")?.unwrap_or(d.via_drill),
            diff_pair_width: child_nm(c, "diff_pair_width")?.or(d.diff_pair_width),
            diff_pair_gap: child_nm(c, "diff_pair_gap")?.or(d.diff_pair_gap),
        })
    };
    let builtin = default_net_class();
    let default = match root
        .children("net_class")
        .find(|c| c.arg(0).map(Atom::text).as_deref() == Some("Default"))
    {
        Some(c) => read(c, &builtin)?,
        None => builtin,
    };
    for c in root.children("net_class") {
        out.push(read(c, &default)?);
    }
    Ok(out)
}

/// Board rules stored in `(setup ...)` by KiCad 5 (KiCad's defaults for what is not there), and `max_error`.
fn legacy_setup(root: &List) -> Result<(RuleSet, Option<Nm>)> {
    let mut r = DEFAULT_RULES;
    let Some(s) = root.child("setup") else {
        return Ok((r, None));
    };
    if let Some(v) = child_nm(s, "clearance_min")? {
        r.min_clearance = v;
    }
    if let Some(v) = child_nm(s, "trace_min")? {
        r.min_track_width = v;
    }
    if let Some(v) = child_nm(s, "via_min_size")? {
        r.min_via_diameter = v;
    }
    if let Some(v) = child_nm(s, "via_min_annulus")? {
        r.min_via_annular_width = Some(v);
    }
    if let Some(v) = child_nm(s, "through_hole_min")?.or(child_nm(s, "via_min_drill")?) {
        r.min_through_drill = v;
    }
    let edge = match child_nm(s, "edge_clearance")? {
        Some(v) => Some(v),
        None => s
            .child("defaults")
            .map(|d| child_nm(d, "edge_clearance"))
            .transpose()?
            .flatten(),
    };
    if let Some(v) = edge {
        r.min_copper_edge_clearance = v;
    }
    Ok((r, child_nm(s, "max_error")?))
}

fn legacy_assignments(root: &List) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for c in root.children("net_class") {
        let class = c.arg(0).map(Atom::text).unwrap_or_default();
        for a in c.children("add_net") {
            if let Some(n) = a.arg(0) {
                out.insert(n.text(), class.clone());
            }
        }
    }
    out
}

/// The parts of a `.kicad_pro` file the model needs.
#[derive(Debug, Default)]
struct Project {
    rules: Option<RuleSet>,
    max_error: Option<Nm>,
    classes: Vec<NetClassDef>,
    /// Per class: its priority (lower first) and whether it sets every field Default would otherwise fill.
    class_meta: BTreeMap<String, (i64, Vec<&'static str>)>,
    /// Net → explicitly assigned classes.
    assignments: BTreeMap<String, Vec<String>>,
    /// Pattern, its regular-expression form when it is one, class.
    patterns: Vec<(String, Option<regex::Regex>, String)>,
}

/// The net-class fields that, when no matching class sets them, make KiCad add Default to a net's
/// effective class (its name then ends in `,Default`). Measured against KiCad 10's dumps of the corpus.
const CLASS_FIELDS: [&str; 11] = [
    "clearance",
    "track_width",
    "via_diameter",
    "via_drill",
    "microvia_diameter",
    "microvia_drill",
    "diff_pair_width",
    "diff_pair_gap",
    "wire_width",
    "bus_width",
    "line_style",
];

fn mm_json(v: &serde_json::Value) -> Option<Nm> {
    // JSON numbers are already floats; go through their shortest text so 0.15 stays 150000 exactly.
    crate::sexpr::parse_fixed(&v.as_f64()?.to_string(), 6)
}

impl Project {
    fn parse(text: &str, legacy_classes: bool) -> Result<Project> {
        let v: serde_json::Value =
            serde_json::from_str(text).map_err(|e| err(format!(".kicad_pro: {e}")))?;
        let mut p = Project::default();
        let r = &v["board"]["design_settings"]["rules"];
        p.max_error = r.get("max_error").and_then(mm_json);
        if r.is_object() {
            let d = DEFAULT_RULES;
            // KiCad's PARAM_SCALED: a value outside the parameter's range loads as the parameter's
            // default (`BOARD_DESIGN_SETTINGS`), which for the annular width is DEFAULT_VIASMINSIZE (0.5 mm),
            // not the 0.1 mm a board with no project gets.
            let ranged = |k: &str, min: Nm, max: Nm, param_default: Nm| {
                r.get(k)
                    .and_then(mm_json)
                    .map(|v| if v < min || v > max { param_default } else { v })
            };
            const MM25: Nm = 25_000_000;
            p.rules = Some(RuleSet {
                min_clearance: ranged("min_clearance", 0, MM25, 0).unwrap_or(d.min_clearance),
                min_track_width: ranged("min_track_width", 0, MM25, 200_000)
                    .unwrap_or(d.min_track_width),
                min_via_diameter: ranged("min_via_diameter", 0, MM25, 500_000)
                    .unwrap_or(d.min_via_diameter),
                min_via_annular_width: ranged("min_via_annular_width", 0, MM25, 500_000)
                    .or(d.min_via_annular_width),
                min_through_drill: ranged("min_through_hole_diameter", 0, MM25, 300_000)
                    .unwrap_or(d.min_through_drill),
                min_hole_clearance: ranged("min_hole_clearance", 0, 100_000_000, 250_000)
                    .or(d.min_hole_clearance),
                min_copper_edge_clearance: ranged(
                    "min_copper_edge_clearance",
                    -10_000,
                    MM25,
                    500_000,
                )
                .unwrap_or(d.min_copper_edge_clearance),
            });
        }
        let ns = &v["net_settings"];
        if let Some(classes) = ns["classes"].as_array() {
            // KiCad's fallback: Default takes the built-in value for what it leaves out (no diff pair: those
            // stay unset); every other class takes Default's.
            let builtin = if legacy_classes {
                default_net_class()
            } else {
                NetClassDef {
                    clearance: 0,
                    track_width: 0,
                    via_diameter: 0,
                    via_drill: 0,
                    diff_pair_width: None,
                    diff_pair_gap: None,
                    ..default_net_class()
                }
            };
            let class_of = |c: &serde_json::Value, d: &NetClassDef| {
                let get = |k: &str| c.get(k).and_then(mm_json);
                NetClassDef {
                    name: c["name"].as_str().unwrap_or_default().to_string(),
                    clearance: get("clearance").unwrap_or(d.clearance),
                    track_width: get("track_width").unwrap_or(d.track_width),
                    via_diameter: get("via_diameter").unwrap_or(d.via_diameter),
                    via_drill: get("via_drill").unwrap_or(d.via_drill),
                    diff_pair_width: get("diff_pair_width").or(d.diff_pair_width),
                    diff_pair_gap: get("diff_pair_gap").or(d.diff_pair_gap),
                }
            };
            let default = classes
                .iter()
                .find(|c| c["name"] == "Default")
                .map_or(builtin.clone(), |c| class_of(c, &builtin));
            for c in classes {
                let name = c["name"].as_str().unwrap_or_default().to_string();
                p.classes.push(class_of(c, &default));
                let missing = CLASS_FIELDS
                    .iter()
                    .copied()
                    .filter(|k| c.get(*k).is_none_or(|v| v.is_null()))
                    .collect();
                p.class_meta
                    .insert(name.clone(), (c["priority"].as_i64().unwrap_or(0), missing));
                // KiCad 6 kept assignments inside each class.
                if let Some(nets) = c["nets"].as_array() {
                    for n in nets.iter().filter_map(|n| n.as_str()) {
                        p.assignments
                            .entry(n.to_string())
                            .or_default()
                            .push(name.clone());
                    }
                }
            }
        }
        if let Some(a) = ns["netclass_assignments"].as_object() {
            for (net, class) in a {
                let list: Vec<String> = match class {
                    serde_json::Value::String(s) => vec![s.clone()],
                    serde_json::Value::Array(v) => v
                        .iter()
                        .filter_map(|s| s.as_str())
                        .map(String::from)
                        .collect(),
                    _ => continue,
                };
                p.assignments.entry(net.clone()).or_default().extend(list);
            }
        }
        if let Some(pats) = ns["netclass_patterns"].as_array() {
            for pat in pats {
                if let (Some(c), Some(pt)) = (pat["netclass"].as_str(), pat["pattern"].as_str()) {
                    // KiCad (`EDA_PATTERN_MATCH_REGEX_ANCHORED`) adds `^` and `$` only where they are missing,
                    // without grouping, so `a|b` becomes `^a|b$`.
                    let mut s = pt.to_string();
                    if !s.starts_with('^') {
                        s.insert(0, '^');
                    }
                    if !s.ends_with('$') {
                        s.push('$');
                    }
                    let re = regex::Regex::new(&s).ok();
                    p.patterns.push((pt.to_string(), re, c.to_string()));
                }
            }
        }
        Ok(p)
    }

    /// KiCad's effective net class name for a net: every class assigned or matched by a pattern (a pattern
    /// matches as a whole-name wildcard, or as a regular expression with a match at the start), by priority,
    /// then `Default` when they leave a field unset. A class name with no definition is an implicit class
    /// that sets nothing. `None` when nothing matches (the net is in Default).
    fn class_of(&self, net: &str) -> Option<String> {
        let mut m: Vec<String> = self.assignments.get(net).cloned().unwrap_or_default();
        for (pat, re, class) in &self.patterns {
            if pattern_hits(pat, re.as_ref(), net) {
                m.push(class.clone());
            }
        }
        m.retain(|c| c != "Default" && !c.is_empty());
        m.sort();
        m.dedup();
        if m.is_empty() {
            return None;
        }
        let meta = |c: &String| {
            self.class_meta
                .get(c)
                .map_or((i64::MAX, &CLASS_FIELDS[..]), |(p, f)| (*p, &f[..]))
        };
        m.sort_by_key(|c| (meta(c).0, c.clone()));
        let unset = CLASS_FIELDS
            .iter()
            .any(|f| m.iter().all(|c| meta(c).1.contains(f)));
        if unset {
            m.push("Default".into());
        }
        Some(m.join(","))
    }
}

/// Whether a net-class pattern matches a net: as a whole-name wildcard, or as its regular expression (`re`)
/// with a match at the start.
fn pattern_hits(pat: &str, re: Option<&regex::Regex>, net: &str) -> bool {
    wildcard(pat, net) || re.is_some_and(|r| r.find(net).is_some_and(|x| x.start() == 0))
}

/// Whether a `.kicad_pro` net-class pattern matches a net, as KiCad matches it.
pub(crate) fn pattern_matches(pat: &str, net: &str) -> bool {
    let mut s = pat.to_string();
    if !s.starts_with('^') {
        s.insert(0, '^');
    }
    if !s.ends_with('$') {
        s.push('$');
    }
    pattern_hits(pat, regex::Regex::new(&s).ok().as_ref(), net)
}

/// KiCad's net-class patterns: `*` and `?` wildcards over the whole name.
fn wildcard(pat: &str, s: &str) -> bool {
    let (p, s): (Vec<char>, Vec<char>) = (pat.chars().collect(), s.chars().collect());
    let (mut pi, mut si, mut star, mut mark) = (0, 0, None, 0);
    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = si;
            pi += 1;
        } else if let Some(st) = star {
            pi = st + 1;
            mark += 1;
            si = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_ids_follow_kicad_10() {
        assert_eq!(layer_id("F.Cu"), Some(0));
        assert_eq!(layer_id("B.Cu"), Some(2));
        assert_eq!(layer_id("In1.Cu"), Some(4));
        assert_eq!(layer_id("In30.Cu"), Some(62));
        assert_eq!(layer_id("User.1"), Some(39));
        assert_eq!(layer_id("User.4"), Some(45));
        assert_eq!(layer_id("F.CrtYd"), Some(31));
        assert_eq!(layer_id("nope"), None);
    }

    #[test]
    fn kicad_5_footprints_dimensions_and_fills_load_like_kicad() {
        let text = r#"(kicad_pcb (version 20171130) (host pcbnew 5.1)
  (layers (0 F.Cu signal) (31 B.Cu signal) (44 Edge.Cuts user))
  (net 0 "") (net 1 GND)
  (module R (layer F.Cu) (at 10 10)
    (pad 1 smd rect (at 0 0) (size 1 1) (layers F.Cu F.Paste F.Mask)))
  (module V (layer F.Cu) (at 20 10) (attr virtual))
  (module S (layer F.Cu) (at 30 10) (attr smd))
  (dimension 25.4 (width 0.15) (layer F.SilkS)
    (gr_text "1.0000 in" (at 5 1) (layer F.SilkS))
    (feature1 (pts (xy 25.4 3) (xy 25.4 0.5)))
    (feature2 (pts (xy 0 3) (xy 0 0.5)))
    (crossbar (pts (xy 0 2) (xy 25.4 2))))
  (zone (net 1) (net_name GND) (layer F.Cu) (min_thickness 0.254)
    (polygon (pts (xy 0 0) (xy 10 0) (xy 10 10) (xy 0 10)))
    (filled_polygon (pts (xy 1 1) (xy 9 1) (xy 9 9) (xy 1 9))))
)"#;
        let b = crate::read_board_str(text, "t.kicad_pcb", None).unwrap();
        let attrs: Vec<_> = b.footprints.iter().map(|f| f.attributes.clone()).collect();
        // No attribute: through-hole, whatever the pads; `virtual`: out of the BOM and position files.
        assert_eq!(attrs[0], vec![FootprintAttr::ThroughHole]);
        assert!(!attrs[1].contains(&FootprintAttr::ThroughHole));
        assert_eq!(attrs[2], vec![FootprintAttr::Smd]);
        let d = crate::dump(&b);
        let dim = d
            .graphics
            .iter()
            .find(|g| g.text.as_deref() == Some("1.0000 in"))
            .unwrap();
        assert_eq!(
            dim.points.as_deref(),
            Some(&[[25_400_000, 3_000_000], [0, 3_000_000]][..])
        );
        // The stored fill is the centre line of a 0.254 mm stroke: KiCad grows it by 0.127 mm.
        assert!(b.zones[0].stroked_fill);
        let fill = &d.zones[0].filled["F.Cu"][0].outer;
        let xs = fill.iter().map(|p| p[0]);
        let (lo, hi) = (xs.clone().min().unwrap(), xs.max().unwrap());
        assert!(
            (lo - 873_000).abs() <= 1 && (hi - 9_127_000).abs() <= 1,
            "{lo} {hi}"
        );
    }

    #[test]
    fn custom_copper_names_become_user_names() {
        let text = r#"(kicad_pcb (version 4) (host pcbnew 4.0.6)
  (layers (0 Top signal) (31 Bottom signal hide) (32 B.Adhes user) (44 Edge.Cuts user))
  (net 0 "") (net 1 GND)
  (segment (start 1 1) (end 2 1) (width 0.25) (layer Bottom) (net 1))
  (via (at 2 1) (size 0.6) (drill 0.3) (layers Top Bottom) (net 1))
)"#;
        let b = crate::read_board_str(text, "t.kicad_pcb", None).unwrap();
        let cu: Vec<_> = b.layers.iter().filter(|l| is_copper(&l.name)).collect();
        assert_eq!((cu[0].id, cu[0].name.as_str()), (0, "F.Cu"));
        assert_eq!(cu[0].user_name.as_deref(), Some("Top"));
        assert_eq!((cu[1].id, cu[1].name.as_str()), (2, "B.Cu"));
        assert_eq!(cu[1].user_name.as_deref(), Some("Bottom"));
        assert_eq!(b.tracks[0].layer, "B.Cu");
        assert_eq!(b.vias[0].layers, ["F.Cu".to_string(), "B.Cu".to_string()]);
        // The tree is kept as written.
        assert_eq!(b.doc.print(), text);

        let hidden = r#"(kicad_pcb (version 4) (layers (0 F.Cu signal hide) (31 B.Cu signal)))"#;
        let b = crate::read_board_str(hidden, "t.kicad_pcb", None).unwrap();
        assert!(b.layers.iter().all(|l| l.user_name.is_none()));

        // The numbers in the file are ignored: the first copper entry is F.Cu and the last B.Cu.
        let swapped = r#"(kicad_pcb (version 3)
  (layers (15 Front signal) (0 Back signal) (28 Edge.Cuts user))
  (segment (start 1 1) (end 2 1) (width 0.25) (layer Front) (net 0)))"#;
        let b = crate::read_board_str(swapped, "t.kicad_pcb", None).unwrap();
        let cu: Vec<_> = b.layers.iter().filter(|l| is_copper(&l.name)).collect();
        assert_eq!((cu[0].id, cu[0].user_name.as_deref()), (0, Some("Front")));
        assert_eq!((cu[1].id, cu[1].user_name.as_deref()), (2, Some("Back")));
        assert_eq!(b.tracks[0].layer, "F.Cu");
    }

    #[test]
    fn leader_text_comes_from_its_override() {
        let leader = |format: &str| {
            let text = format!(
                r#"(kicad_pcb (version 20240108)
  (dimension (type leader) (layer "F.SilkS") (pts (xy 0 0) (xy 1 1))
    (format (prefix "") (suffix ""){format})
    (gr_text "Leader" (at 3 1 0) (layer "F.SilkS"))))"#
            );
            let b = crate::read_board_str(&text, "t.kicad_pcb", None).unwrap();
            b.graphics[0].text.clone().unwrap()
        };
        assert_eq!(leader(""), "");
        assert_eq!(
            leader(r#" (units 0) (units_format 0) (override_value "Leader")"#),
            "Leader"
        );
        assert_eq!(
            leader(r#" (units 0) (units_format 1) (override_value "X")"#),
            "X in"
        );
    }

    #[test]
    fn project_rules_out_of_range_load_as_kicads_parameter_default() {
        let pro = r#"{"board": {"design_settings": {"rules": {
            "min_via_annular_width": -0.0635, "min_clearance": 0.2}}}}"#;
        let p = Project::parse(pro, false).unwrap();
        let r = p.rules.unwrap();
        assert_eq!(r.min_via_annular_width, Some(500_000));
        assert_eq!(r.min_clearance, 200_000);
    }

    #[test]
    fn default_class_fields_left_out_of_the_project_are_unset() {
        let pro = r#"{"net_settings": {"classes": [{"name": "Default", "clearance": 0.4, "track_width": 0.76}]}}"#;
        let c = &Project::parse(pro, false).unwrap().classes[0];
        assert_eq!((c.clearance, c.track_width), (400_000, 760_000));
        assert_eq!((c.via_diameter, c.via_drill), (0, 0));
    }

    #[test]
    fn kicad_4_dimensions_and_arcs_load_like_kicad() {
        let text = r#"(kicad_pcb (version 4)
  (dimension 25.4 (width 0.254) (layer F.Fab)
    (gr_text "1 In" (at 0 0) (layer F.Fab))
    (feature1 (pts (xy 10 0) (xy 10 5)))
    (feature2 (pts (xy 35.4 0) (xy 35.4 5))))
  (gr_arc (start 0 0) (end 1 0) (angle -90) (layer Edge.Cuts) (width 0.15)))"#;
        let b = crate::read_board_str(text, "t.kicad_pcb", None).unwrap();
        // KiCad writes the text afresh, in the units the old text named.
        assert_eq!(b.graphics[0].text.as_deref(), Some("1.0000 in"));
        // A negative angle swaps the arc's ends.
        match b.graphics[1].geom {
            Geom::Arc { start, end, .. } => {
                assert_eq!((start, end), ([0, -1_000_000], [1_000_000, 0]))
            }
            ref g => panic!("{g:?}"),
        }
    }

    #[test]
    fn legacy_text_like_kicad_loads_it() {
        assert_eq!(legacy_text_vars("90%RH"), "90${REFERENCE}H");
        assert_eq!(legacy_text_vars("%V / %R"), "${VALUE} / ${REFERENCE}");
        let old = Some(20210000);
        let o = |s: &str| legacy_overbar(old, s.to_string());
        assert_eq!(o("~RESET~"), "~{RESET}");
        assert_eq!(o("~CS"), "~{CS}");
        assert_eq!(o("~WR EN"), "~{WR} EN");
        assert_eq!(o("A~~B"), "A~B");
        assert_eq!(o("~"), "~");
        assert_eq!(o("~{done}"), "~{done}");
        assert_eq!(o("x~~{y"), "x~~{y");
        assert_eq!(legacy_overbar(Some(20210606), "~RESET~".into()), "~RESET~");
    }

    #[test]
    fn wildcards() {
        assert!(wildcard("*", "GND"));
        assert!(wildcard("USB_D?", "USB_DP"));
        assert!(wildcard("/*/VCC", "/a/b/VCC"));
        assert!(!wildcard("USB*", "GND"));
    }

    #[test]
    fn legacy_arc_turns_the_right_way() {
        // Centre (0,0), start (1,0), 90°: KiCad goes clockwise on screen (y down) to (0,1).
        let (mid, end) = legacy_arc([0, 0], [1_000_000, 0], 90.0);
        assert_eq!(end, [0, 1_000_000]);
        assert_eq!(mid, [707_107, 707_107]);
    }
}
