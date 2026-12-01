//! The canonical board dump: a plain JSON description of a board that can be compared with KiCad's own.
//!
//! These types mirror `schema/board-dump.schema.json` field for field;
//! the test `tests/schema.rs` keeps them in step. Change both together, never one.
//! Lengths are nanometres, angles tenths of a degree (`0..3600`), points `[x, y]`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub type Nm = i64;
pub type Point = [Nm; 2];
/// Net name, or `None` for no net.
pub type NetRef = Option<String>;

pub const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardDump {
    pub format: u32,
    pub source: Source,
    pub board: Board,
    pub nets: Vec<Net>,
    pub footprints: Vec<Footprint>,
    pub tracks: Vec<Track>,
    pub arcs: Vec<Arc>,
    pub vias: Vec<Via>,
    pub zones: Vec<Zone>,
    pub graphics: Vec<Graphic>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub generator: String,
    pub file: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_version: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Board {
    pub thickness: Nm,
    pub outline: Vec<Polygon>,
    pub layers: Vec<Layer>,
    pub rules: Rules,
    pub net_classes: Vec<NetClass>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    pub id: i32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_name: Option<String>,
    pub kind: LayerKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerKind {
    Signal,
    Power,
    Mixed,
    Jumper,
    User,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    pub min_clearance: Nm,
    pub min_track_width: Nm,
    pub min_via_diameter: Nm,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_via_annular_width: Option<Nm>,
    pub min_through_drill: Nm,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_hole_clearance: Option<Nm>,
    pub min_copper_edge_clearance: Nm,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetClass {
    pub name: String,
    pub clearance: Nm,
    pub track_width: Nm,
    pub via_diameter: Nm,
    pub via_drill: Nm,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_pair_width: Option<Nm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_pair_gap: Option<Nm>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Net {
    pub name: String,
    pub class: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Polygon {
    pub outer: Vec<Point>,
    pub holes: Vec<Vec<Point>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Front,
    Back,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FootprintAttr {
    Smd,
    ThroughHole,
    BoardOnly,
    ExcludeFromPosFiles,
    ExcludeFromBom,
    Dnp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Footprint {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    pub reference: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    pub lib_id: String,
    pub position: Point,
    pub rotation: i32,
    pub side: Side,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
    pub attributes: Vec<FootprintAttr>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub courtyard: Option<BTreeMap<String, Vec<Polygon>>>,
    pub pads: Vec<Pad>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PadKind {
    Smd,
    ThruHole,
    NpThruHole,
    Connect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PadShape {
    Circle,
    Rect,
    Oval,
    Trapezoid,
    Roundrect,
    ChamferedRect,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrillShape {
    Circle,
    Oblong,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drill {
    pub shape: DrillShape,
    pub size: Point,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<Point>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pad {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    pub number: String,
    pub kind: PadKind,
    pub shape: PadShape,
    pub position: Point,
    pub rotation: i32,
    pub size: Point,
    pub layers: Vec<String>,
    /// `None` serialises as `null` (required field).
    #[serde(default)]
    pub drill: Option<Drill>,
    pub net: NetRef,
    pub polygons: BTreeMap<String, Vec<Polygon>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    pub start: Point,
    pub end: Point,
    pub width: Nm,
    pub layer: String,
    pub net: NetRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arc {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    pub start: Point,
    pub mid: Point,
    pub end: Point,
    pub width: Nm,
    pub layer: String,
    pub net: NetRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViaKind {
    Through,
    BlindBuried,
    Micro,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Via {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    pub position: Point,
    pub diameter: Nm,
    pub drill: Nm,
    pub layers: [String; 2],
    pub kind: ViaKind,
    pub net: NetRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Keepout {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracks: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vias: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pads: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copper_pour: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footprints: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Zone {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub net: NetRef,
    pub layers: Vec<String>,
    pub priority: i32,
    pub outline: Polygon,
    /// `None` (`null`) for a copper zone.
    pub keepout: Option<Keepout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_thickness: Option<Nm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearance: Option<Nm>,
    pub filled: BTreeMap<String, Vec<Polygon>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphicKind {
    Line,
    Arc,
    Circle,
    Rect,
    Polygon,
    Curve,
    Text,
    Textbox,
    Dimension,
    Image,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graphic {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uuid: Option<String>,
    pub layer: String,
    pub kind: GraphicKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<Point>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<Nm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}
