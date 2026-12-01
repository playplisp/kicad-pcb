//! The canonical dump (`schema/board-dump.schema.json`) from the model.
//!
//! Follows the order rules in `schema/README.md` and the choices KiCad's own dump script makes where the
//! schema leaves them open (copper layers only in `board.layers`; pad layers limited to the board's
//! enabled layers; polygons only on copper layers the pad flashes; board-level drawings only).

use crate::dump::*;
use crate::geom::{self, Edge};
use crate::model::{self, Board as MBoard, Geom, PtsItem};
use std::collections::{BTreeMap, BTreeSet};

/// Ends of courtyard drawings closer than this join (`FOOTPRINT::BuildCourtyardCaches`: 0.02 mm).
const CHAIN_TOL: f64 = 20_000.0;

/// Ends of Edge.Cuts drawings closer than this join (`BOARD::GetOutlinesChainingEpsilon`, default
/// `DEFAULT_CHAINING_EPSILON_MM`: 0.01 mm).
const BOARD_CHAIN_TOL: f64 = 10_000.0;

/// KiCad's courtyard shrink (`FOOTPRINT::BuildCourtyardCaches`), measured on the corpus: 5 µm on every board.
const COURTYARD_DEFLATE: f64 = 5_000.0;

/// Degrees to tenths in 0..3600, as KiCad does for a pad: normalise to [0, 360), then round half away from
/// zero (so -91.45° is 2686).
fn norm_angle(deg: f64) -> i32 {
    ((deg.rem_euclid(360.0) * 10.0).round() as i64).rem_euclid(3600) as i32
}

/// The same for a footprint, whose angle KiCad keeps in (-180, 180] (so -91.45° rounds to -915, 2685).
fn norm_angle_fp(deg: f64) -> i32 {
    let mut a = deg;
    if !(a > -180.0 && a <= 180.0) {
        a = deg.rem_euclid(360.0);
        if a > 180.0 {
            a -= 360.0;
        }
    }
    ((a * 10.0).round() as i64).rem_euclid(3600) as i32
}

fn poly_from(items: &[PtsItem]) -> Polygon {
    Polygon {
        outer: geom::pts_points(items).into_iter().map(geom::ip).collect(),
        holes: vec![],
    }
}

/// The board's layer names in their sorted order, expanded from a pad's or a zone's layer list.
fn expand_layers(names: &[String], enabled: &BTreeSet<(i32, String)>) -> Vec<String> {
    let mut out: BTreeSet<(i32, String)> = BTreeSet::new();
    for n in names {
        let n = &model::file_layer(n);
        let matches: Vec<&(i32, String)> = match n.as_str() {
            "*.Cu" => enabled
                .iter()
                .filter(|(_, l)| model::is_copper(l))
                .collect(),
            "F&B.Cu" => enabled
                .iter()
                .filter(|(_, l)| l == "F.Cu" || l == "B.Cu")
                .collect(),
            s if s.starts_with("*.") => {
                let suffix = &s[1..];
                enabled
                    .iter()
                    .filter(|(_, l)| l.ends_with(suffix))
                    .collect()
            }
            s if s.starts_with("F&B.") => {
                let suffix = &s[3..];
                enabled
                    .iter()
                    .filter(|(_, l)| {
                        l.ends_with(suffix) && (l.starts_with("F.") || l.starts_with("B."))
                    })
                    .collect()
            }
            s => enabled.iter().filter(|(_, l)| l == s).collect(),
        };
        out.extend(matches.into_iter().cloned());
    }
    out.into_iter()
        .map(|(_, n)| model::canonical_layer(&n))
        .collect()
}

/// All layers KiCad treats as enabled: the `(layers ...)` table. Courtyard and fab layers that a file
/// leaves out are still known to KiCad, but a pad only keeps the enabled ones.
fn enabled_layers(b: &MBoard) -> BTreeSet<(i32, String)> {
    b.layers
        .iter()
        .map(|l| (l.id, model::file_layer(&l.name)))
        .collect()
}

fn pad_dump(
    b: &MBoard,
    f: &model::Footprint,
    p: &model::Pad,
    enabled: &BTreeSet<(i32, String)>,
) -> Pad {
    let layers = expand_layers(&p.layers, enabled);
    let drill = match (&p.drill, p.kind) {
        (Some(d), PadKind::ThruHole | PadKind::NpThruHole) if d.size[0] > 0 => Some(Drill {
            shape: if d.oblong {
                DrillShape::Oblong
            } else {
                DrillShape::Circle
            },
            size: d.size,
            offset: d.offset.filter(|o| *o != [0, 0]),
        }),
        // KiCad gives a plated pad without a drill a 1 nm hole.
        (None, PadKind::ThruHole) => Some(Drill {
            shape: DrillShape::Circle,
            size: [1, 1],
            offset: None,
        }),
        _ => None,
    };
    let mut polygons = BTreeMap::new();
    for l in layers.iter().filter(|l| model::is_copper(l)) {
        if !flashes(b, f, p, l) {
            continue;
        }
        let polys = clean(geom::pad_polygons(f, p, l));
        if !polys.is_empty() {
            polygons.insert(l.clone(), polys);
        }
    }
    let has_copper = layers.iter().any(|l| model::is_copper(l))
        && (p.kind != PadKind::NpThruHole || flashes(b, f, p, "F.Cu"));
    Pad {
        uuid: p.uuid.clone(),
        // KiCad's reader drops the number of an unplated hole.
        number: if p.kind == PadKind::NpThruHole {
            String::new()
        } else {
            p.number.clone()
        },
        kind: p.kind,
        shape: p.shape,
        position: geom::pad_position(f, p),
        rotation: norm_angle(p.rotation),
        size: p.size,
        layers,
        drill,
        // `BOARD_CONNECTED_ITEM::SetNetCode` gives net 0 to an item with no copper: an unplated hole whose hole
        // covers its pad, or a pad on no copper layer.
        net: if has_copper { p.net.clone() } else { None },
        polygons,
    }
}

/// Whether the pad has copper on `layer` (KiCad: `FlashLayer`). A plated pad set to remove unused layers
/// keeps copper on the outer layers when it keeps end layers, on the layers its zone connections name, and
/// where a track, arc or via of its net ends inside it.
fn flashes(b: &MBoard, f: &model::Footprint, p: &model::Pad, layer: &str) -> bool {
    if p.kind == PadKind::NpThruHole {
        // An unplated hole has no copper only when its hole covers a pad of the same shape: a circle pad with a
        // round hole, or an oval pad with an oblong hole, no offset, hole at least as big as the pad.
        let Some(d) = p.drill.as_ref() else {
            return true;
        };
        let centred = p.offset.is_none_or(|o| o == [0, 0]);
        return match (p.shape, d.oblong) {
            (PadShape::Circle, false) => !(centred && d.size[0] >= p.size[0]),
            (PadShape::Oval, true) => {
                !(centred && d.size[0] >= p.size[0] && d.size[1] >= p.size[1])
            }
            _ => true,
        };
    }
    if !p.remove_unused_layers {
        return true;
    }
    if p.keep_end_layers && (layer == "F.Cu" || layer == "B.Cu") {
        return true;
    }
    if p.zone_layers.iter().any(|l| l == layer) {
        return true;
    }
    let Some(net) = &p.net else { return false };
    let polys = geom::pad_polygons(f, p, layer);
    let touches = |pt: Point| {
        polys.iter().any(|q| {
            geom::inside(
                geom::fp(pt),
                &q.outer.iter().map(|v| geom::fp(*v)).collect::<Vec<_>>(),
            )
        })
    };
    b.tracks.iter().any(|t| {
        t.layer == layer && t.net.as_ref() == Some(net) && (touches(t.start) || touches(t.end))
    }) || b.arcs.iter().any(|t| {
        t.layer == layer && t.net.as_ref() == Some(net) && (touches(t.start) || touches(t.end))
    }) || b
        .vias
        .iter()
        .any(|v| v.net.as_ref() == Some(net) && via_spans(v, layer) && touches(v.position))
}

/// Whether a via has copper on `layer`.
fn via_spans(v: &model::Via, layer: &str) -> bool {
    let id = |n: &str| model::layer_id(n).map(|i| if n == "B.Cu" { i32::MAX } else { i });
    match (id(&v.layers[0]), id(&v.layers[1]), id(layer)) {
        (Some(a), Some(b), Some(l)) => a.min(b) <= l && l <= a.max(b),
        _ => false,
    }
}

fn courtyard(f: &model::Footprint) -> Option<BTreeMap<String, Vec<Polygon>>> {
    let mut out = BTreeMap::new();
    for (side, layer) in [("back", "B.CrtYd"), ("front", "F.CrtYd")] {
        let edges: Vec<Edge> = f
            .graphics
            .iter()
            .filter(|g| model::file_layer(&g.layer) == layer)
            .filter_map(|g| geom::edge(g, &|p| geom::fp_to_board(f, p)))
            .collect();
        if edges.is_empty() {
            continue;
        }
        let (polys, broken) = geom::build_outlines(edges, CHAIN_TOL);
        // KiCad keeps no courtyard on a side where a drawing does not close (`ConvertOutlineToPolygon` fails).
        if broken {
            continue;
        }
        // KiCad shrinks a courtyard by 5 µm, so courtyards that touch do not collide. The shrink also removes
        // the small jog a gap between two drawings leaves, so merge vertices within the join distance first.
        let merge = |r: &[Point]| -> Vec<Point> {
            let mut v: Vec<Point> = Vec::with_capacity(r.len());
            for p in r {
                if v.last().is_none_or(|q: &Point| dist(*q, *p) > CHAIN_TOL) {
                    v.push(*p);
                }
            }
            while v.len() > 3 && dist(v[0], *v.last().unwrap()) <= CHAIN_TOL {
                v.pop();
            }
            v
        };
        // A courtyard whose edges overlap fails KiCad's last check: it keeps the polygons as built, unshrunk.
        if geom::kicad_self_intersects(&polys) {
            let polys = clean(polys);
            if !polys.is_empty() {
                out.insert(side.to_string(), polys);
            }
            continue;
        }
        let polys: Vec<Polygon> = polys
            .into_iter()
            .map(|p| Polygon {
                outer: geom::offset_ring(&merge(&p.outer), COURTYARD_DEFLATE),
                holes: p
                    .holes
                    .iter()
                    .map(|h| geom::offset_ring(&merge(h), -COURTYARD_DEFLATE))
                    .collect(),
            })
            .collect();
        let polys = clean(polys);
        if !polys.is_empty() {
            out.insert(side.to_string(), polys);
        }
    }
    (!out.is_empty()).then_some(out)
}

fn graphic_dump(g: &model::Graphic) -> Option<Graphic> {
    let kind = match g.head.as_str() {
        "gr_line" => GraphicKind::Line,
        "gr_arc" => GraphicKind::Arc,
        "gr_circle" => GraphicKind::Circle,
        "gr_rect" => GraphicKind::Rect,
        "gr_poly" => GraphicKind::Polygon,
        "gr_curve" => GraphicKind::Curve,
        "gr_text" => GraphicKind::Text,
        "gr_text_box" => GraphicKind::Textbox,
        "dimension" => GraphicKind::Dimension,
        "image" => GraphicKind::Image,
        _ => return None,
    };
    let shape = matches!(
        kind,
        GraphicKind::Line
            | GraphicKind::Arc
            | GraphicKind::Circle
            | GraphicKind::Rect
            | GraphicKind::Polygon
            | GraphicKind::Curve
    );
    let points = match &g.geom {
        Geom::Line { start, end } | Geom::Rect { start, end } => vec![*start, *end],
        Geom::Arc { start, mid, end } => vec![*start, *mid, *end],
        Geom::Circle { center, end } => vec![*center, *end],
        Geom::Poly(items) => geom::pts_points(items).into_iter().map(geom::ip).collect(),
        Geom::Bezier(c) => c.to_vec(),
        Geom::Text { at } => vec![*at],
        Geom::Other(p) if kind == GraphicKind::Dimension => p.iter().take(2).copied().collect(),
        Geom::Other(p) => p.clone(),
    };
    Some(Graphic {
        uuid: g.uuid.clone(),
        layer: model::canonical_layer(&g.layer),
        kind,
        points: Some(points),
        width: if shape {
            Some(effective_width(g))
        } else {
            None
        },
        filled: if shape {
            Some(g.filled.unwrap_or(false))
        } else {
            None
        },
        text: g.text.clone(),
    })
}

/// JSON text with object keys sorted and no spaces (Python's `json.dumps(sort_keys=True, separators=(",", ":"),
/// ensure_ascii=False)`).
fn canonical(v: &serde_json::Value) -> String {
    use serde_json::Value as V;
    match v {
        V::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            let parts: Vec<String> = keys
                .iter()
                .map(|k| format!("{}:{}", V::String((*k).clone()), canonical(&m[*k])))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        V::Array(a) => format!(
            "[{}]",
            a.iter().map(canonical).collect::<Vec<_>>().join(",")
        ),
        other => other.to_string(),
    }
}

/// The last sort key of every list (`schema/README.md`, "Ties"): the entry's canonical JSON without its uuid,
/// then the uuid.
fn tie<T: serde::Serialize>(e: &T) -> (String, String) {
    let mut v = serde_json::to_value(e).unwrap_or_default();
    let uuid = v
        .as_object_mut()
        .and_then(|o| o.remove("uuid"))
        .and_then(|u| u.as_str().map(String::from));
    (canonical(&v), uuid.unwrap_or_default())
}

/// An `Option<String>` as an owned sort key: `None` first.
fn optk(v: &Option<String>) -> (u8, Option<String>) {
    (v.is_some() as u8, v.clone())
}

/// Polygons as the dump keeps them: an outline or a hole with fewer than 3 points has no area and is left out
/// (an outline with its holes); the schema needs 3.
fn clean(polys: Vec<Polygon>) -> Vec<Polygon> {
    polys
        .into_iter()
        .filter(|p| p.outer.len() >= 3)
        .map(|mut p| {
            p.holes.retain(|h| h.len() >= 3);
            p
        })
        .collect()
}

fn dist(a: Point, b: Point) -> f64 {
    ((a[0] - b[0]) as f64).hypot((a[1] - b[1]) as f64)
}

/// A growing bounding box.
#[derive(Clone, Copy)]
struct BBox([f64; 4]);

impl BBox {
    fn new() -> BBox {
        BBox([f64::MAX, f64::MAX, f64::MIN, f64::MIN])
    }
    fn add(&mut self, p: geom::P, grow: f64) {
        let b = &mut self.0;
        *b = [
            b[0].min(p[0] - grow),
            b[1].min(p[1] - grow),
            b[2].max(p[0] + grow),
            b[3].max(p[1] + grow),
        ];
    }
    fn is_empty(&self) -> bool {
        self.0[0] > self.0[2]
    }
    fn polygon(&self) -> Polygon {
        let [x0, y0, x1, y1] = self.0.map(|v| v.round() as i64);
        Polygon {
            outer: vec![[x1, y1], [x0, y1], [x0, y0], [x1, y0]],
            holes: vec![],
        }
    }
}

/// A drawing's stroke width as KiCad's reader leaves it: an unfilled shape with no positive width gets 0.1 mm
/// (`DEFAULT_LINE_WIDTH`); a filled one keeps its width, a negative one ("default") reads as 0.
fn effective_width(g: &model::Graphic) -> Nm {
    let w = g.width.unwrap_or(0);
    if w <= 0 && !g.filled.unwrap_or(false) {
        100_000
    } else {
        w.max(0)
    }
}

/// A drawing's points (arcs and circles as segments) and its half stroke width; none for text.
fn graphic_extent(
    g: &model::Graphic,
    place: &dyn Fn(Point) -> Point,
) -> Option<(Vec<geom::P>, f64)> {
    let pts = geom::edge(g, place)?.points();
    Some((pts, effective_width(g) as f64 / 2.0))
}

/// The board outline as KiCad builds it (`BuildBoardPolygonOutlines`): the closed Edge.Cuts loops; when a
/// drawing does not close, the bounding box of the Edge.Cuts drawings (stroke included); when there is no
/// Edge.Cuts drawing at all, the bounding box of the board's items. That last box leaves out text, whose size
/// needs the font, so a board without an outline and with text outside its other items differs from KiCad.
/// `isCopperOutside`: whether some pad of the footprint has no part inside `shape`.
fn copper_outside(f: &model::Footprint, shape: &[Polygon]) -> bool {
    f.pads.iter().any(|p| {
        // The pad's shape on each layer its padstack defines (one, unless the padstack differs by layer).
        let mut layers = vec!["F.Cu".to_string()];
        layers.extend(
            p.padstack
                .iter()
                .map(|l| match l.layer.as_str() {
                    // `ForEachUniqueLayer` also tests the inner layers' shape.
                    "Inner" => "In1.Cu".to_string(),
                    _ => l.layer.clone(),
                })
                .filter(|l| l.ends_with(".Cu")),
        );
        layers.dedup();
        layers
            .iter()
            .any(|l| !geom::overlaps(&geom::pad_polygons(f, p, l), shape))
    })
}

fn board_outline(b: &MBoard, edges: Vec<Edge>) -> Vec<Polygon> {
    let edge_graphics = || {
        b.graphics
            .iter()
            .filter(|g| g.layer == "Edge.Cuts")
            .map(|g| (g, None))
            .chain(b.footprints.iter().flat_map(|f| {
                f.graphics
                    .iter()
                    .filter(|g| g.layer == "Edge.Cuts")
                    .map(move |g| (g, Some(f)))
            }))
    };
    let extent = |g: &model::Graphic, f: Option<&model::Footprint>| match f {
        Some(f) => graphic_extent(g, &|p| geom::fp_to_board(f, p)),
        None => graphic_extent(g, &|p| p),
    };
    if !edges.is_empty() {
        // `BuildBoardPolygonOutlines`: first each footprint's own Edge.Cuts drawings. When they close into a
        // shape that leaves a pad outside, or into more than one shape, they are cut-outs (holes in the board);
        // otherwise they stay in the drawings the board outline is built from.
        let mut fp_holes: Vec<Polygon> = Vec::new();
        let mut cut_out = vec![false; b.footprints.len()];
        for (i, f) in b.footprints.iter().enumerate() {
            let fe: Vec<Edge> = f
                .graphics
                .iter()
                .filter(|g| g.layer == "Edge.Cuts")
                .filter_map(|g| geom::edge(g, &|p| geom::fp_to_board(f, p)))
                .collect();
            if fe.is_empty() {
                continue;
            }
            let (polys, broken) = geom::build_outlines(fe, BOARD_CHAIN_TOL);
            let success = !broken && !geom::kicad_self_intersects(&polys);
            if success && (polys.len() > 1 || copper_outside(f, &polys)) {
                fp_holes.extend(polys);
                cut_out[i] = true;
            }
        }
        // In KiCad's list order (`BOARD::Visit`): footprints' drawings first, then the board's.
        let mut seg_list: Vec<Edge> = Vec::new();
        for (f, _) in b.footprints.iter().zip(&cut_out).filter(|(_, c)| !**c) {
            seg_list.extend(
                f.graphics
                    .iter()
                    .filter(|g| g.layer == "Edge.Cuts")
                    .filter_map(|g| geom::edge(g, &|p| geom::fp_to_board(f, p))),
            );
        }
        seg_list.extend(
            b.graphics
                .iter()
                .filter(|g| g.layer == "Edge.Cuts")
                .filter_map(|g| geom::edge(g, &|p| p)),
        );
        let mut outline = Vec::new();
        if !seg_list.is_empty() {
            let (o, broken) = geom::build_outlines(seg_list, BOARD_CHAIN_TOL);
            if !broken && !geom::kicad_self_intersects(&o) {
                outline = o;
            }
        }
        if outline.is_empty() {
            // No closed outline: the bounding box of the Edge.Cuts drawings, stroke included.
            let mut bb = BBox::new();
            for (g, f) in edge_graphics() {
                if let Some((pts, grow)) = extent(g, f) {
                    pts.into_iter().for_each(|p| bb.add(p, grow));
                }
            }
            outline = vec![bb.polygon()];
        }
        // The footprint cut-outs are subtracted from whatever outline there is.
        return if fp_holes.is_empty() {
            outline
        } else {
            geom::subtract(&outline, &fp_holes)
        };
    }
    let mut bb = BBox::new();
    for g in &b.graphics {
        if let Some((pts, grow)) = extent(g, None) {
            pts.into_iter().for_each(|p| bb.add(p, grow));
        }
    }
    for f in &b.footprints {
        for g in &f.graphics {
            if let Some((pts, grow)) = extent(g, Some(f)) {
                pts.into_iter().for_each(|p| bb.add(p, grow));
            }
        }
        for p in &f.pads {
            for l in ["F.Cu", "B.Cu"] {
                for poly in geom::pad_polygons(f, p, l) {
                    poly.outer.iter().for_each(|v| bb.add(geom::fp(*v), 0.0));
                }
            }
        }
    }
    for t in &b.tracks {
        for p in [t.start, t.end] {
            bb.add(geom::fp(p), t.width as f64 / 2.0);
        }
    }
    for a in &b.arcs {
        for p in geom::arc_points(geom::fp(a.start), geom::fp(a.mid), geom::fp(a.end)) {
            bb.add(p, a.width as f64 / 2.0);
        }
    }
    for v in &b.vias {
        bb.add(geom::fp(v.position), v.diameter as f64 / 2.0);
    }
    for z in b
        .zones
        .iter()
        .filter(|z| z.outlines.first().is_some_and(|o| !o.is_empty()))
    {
        for o in &z.outlines {
            geom::pts_points(o).into_iter().for_each(|p| bb.add(p, 0.0));
        }
    }
    if bb.is_empty() {
        return vec![];
    }
    vec![bb.polygon()]
}

/// The canonical dump of a board.
pub fn dump(b: &MBoard) -> BoardDump {
    let enabled = enabled_layers(b);

    // Board outline: Edge.Cuts drawings on the board and in footprints.
    let mut edges: Vec<Edge> = b
        .graphics
        .iter()
        .filter(|g| g.layer == "Edge.Cuts")
        .filter_map(|g| geom::edge(g, &|p| p))
        .collect();
    for f in &b.footprints {
        edges.extend(
            f.graphics
                .iter()
                .filter(|g| g.layer == "Edge.Cuts")
                .filter_map(|g| geom::edge(g, &|p| geom::fp_to_board(f, p))),
        );
    }
    let outline = clean(board_outline(b, edges));

    let layers = b
        .layers
        .iter()
        .filter(|l| model::is_copper(&l.name))
        .map(|l| Layer {
            id: l.id,
            name: l.name.clone(),
            user_name: l.user_name.clone().filter(|u| u != &l.name),
            kind: l.kind,
        })
        .collect();

    let r = &b.rules;
    let rules = Rules {
        min_clearance: r.min_clearance,
        min_track_width: r.min_track_width,
        min_via_diameter: r.min_via_diameter,
        min_via_annular_width: r.min_via_annular_width,
        min_through_drill: r.min_through_drill,
        min_hole_clearance: r.min_hole_clearance,
        min_copper_edge_clearance: r.min_copper_edge_clearance,
    };
    let net_classes = b
        .net_classes
        .iter()
        .map(|c| NetClass {
            name: c.name.clone(),
            clearance: c.clearance,
            track_width: c.track_width,
            via_diameter: c.via_diameter,
            via_drill: c.via_drill,
            diff_pair_width: c.diff_pair_width,
            diff_pair_gap: c.diff_pair_gap,
        })
        .collect();
    let nets = b
        .nets
        .iter()
        .map(|(n, c)| Net {
            name: n.clone(),
            class: c.clone(),
        })
        .collect();

    let mut footprints: Vec<Footprint> = b
        .footprints
        .iter()
        .map(|f| {
            let mut pads: Vec<Pad> = f.pads.iter().map(|p| pad_dump(b, f, p, &enabled)).collect();
            pads.sort_by_cached_key(|p| (p.number.clone(), p.position, tie(p)));
            Footprint {
                uuid: f.uuid.clone(),
                reference: f.reference.clone(),
                value: Some(f.value.clone().unwrap_or_default()),
                lib_id: f.lib_id.clone(),
                position: f.position,
                rotation: norm_angle_fp(f.rotation),
                side: if f.back { Side::Back } else { Side::Front },
                locked: f.locked.then_some(true),
                attributes: f.attributes.clone(),
                courtyard: courtyard(f),
                pads,
            }
        })
        .collect();
    footprints.sort_by_cached_key(|f| (f.reference.clone(), optk(&f.uuid), tie(f)));

    let mut tracks: Vec<Track> = b
        .tracks
        .iter()
        .map(|t| {
            let (start, end) = if t.end < t.start {
                (t.end, t.start)
            } else {
                (t.start, t.end)
            };
            Track {
                uuid: t.uuid.clone(),
                start,
                end,
                width: t.width,
                layer: t.layer.clone(),
                net: t.net.clone(),
                locked: t.locked.then_some(true),
            }
        })
        .collect();
    tracks.sort_by_cached_key(|t| (t.layer.clone(), optk(&t.net), t.start, t.end, tie(t)));

    let mut arcs: Vec<Arc> = b
        .arcs
        .iter()
        .map(|t| Arc {
            uuid: t.uuid.clone(),
            start: t.start,
            mid: t.mid,
            end: t.end,
            width: t.width,
            layer: t.layer.clone(),
            net: t.net.clone(),
            locked: t.locked.then_some(true),
        })
        .collect();
    arcs.sort_by_cached_key(|t| (t.layer.clone(), optk(&t.net), t.start, t.mid, t.end, tie(t)));

    let mut vias: Vec<Via> = b
        .vias
        .iter()
        .map(|v| {
            let mut layers = v.layers.clone();
            layers.sort_by_key(|n| {
                model::layer_id(n).map(|id| if n == "B.Cu" { i32::MAX } else { id })
            });
            Via {
                uuid: v.uuid.clone(),
                position: v.position,
                diameter: v.diameter,
                drill: v.drill,
                layers,
                kind: v.kind,
                net: v.net.clone(),
                locked: v.locked.then_some(true),
            }
        })
        .collect();
    vias.sort_by_cached_key(|v| (v.position, optk(&v.net), tie(v)));

    let mut zones: Vec<Zone> = b
        .zones
        .iter()
        // KiCad deletes a zone without an outline when it loads the board.
        .filter(|z| z.outlines.first().is_some_and(|o| !o.is_empty()))
        .filter_map(|z| {
            let layers = expand_layers(&z.layers, &enabled);
            let rule_area = z.keepout.is_some();
            let mut outline = poly_from(z.outlines.first()?);
            outline.holes = z
                .outlines
                .iter()
                .skip(1)
                .map(|h| poly_from(h).outer)
                .collect();
            // An outline with fewer than 3 points has no area: the zone is left out.
            let outline = clean(vec![outline]).pop()?;
            Some(Zone {
                uuid: z.uuid.clone(),
                name: z.name.clone().filter(|n| !n.is_empty()),
                net: if rule_area { None } else { z.net.clone() },
                layers,
                priority: z.priority,
                outline,
                keepout: z.keepout.as_ref().map(|k| Keepout {
                    tracks: Some(k.tracks.unwrap_or(false)),
                    vias: Some(k.vias.unwrap_or(false)),
                    pads: Some(k.pads.unwrap_or(false)),
                    copper_pour: Some(k.copper_pour.unwrap_or(false)),
                    footprints: Some(k.footprints.unwrap_or(false)),
                }),
                min_thickness: if rule_area {
                    None
                } else {
                    Some(z.min_thickness.unwrap_or(0))
                },
                clearance: if rule_area { None } else { z.clearance },
                filled: if rule_area {
                    BTreeMap::new()
                } else {
                    z.filled
                        .iter()
                        .map(|(l, ps)| {
                            let mut ps = clean(ps.iter().map(|p| poly_from(p)).collect());
                            // KiCad 5 fills: the stored polygons are the centre line of the fill's stroke.
                            if z.stroked_fill {
                                let grow = z.min_thickness.unwrap_or(0) / 2;
                                ps = clean(geom::inflate_round(&ps, grow as f64));
                            }
                            (model::canonical_layer(l), ps)
                        })
                        .filter(|(_, ps): &(String, Vec<Polygon>)| !ps.is_empty())
                        .collect()
                },
            })
        })
        .collect();
    zones.sort_by_cached_key(|z| {
        (
            z.layers.first().cloned().unwrap_or_default(),
            z.priority,
            optk(&z.net),
            optk(&z.uuid),
            tie(z),
        )
    });

    let mut graphics: Vec<Graphic> = b.graphics.iter().filter_map(graphic_dump).collect();
    graphics.sort_by_cached_key(|g| {
        let points = (g.points.is_some() as u8, g.points.clone());
        (
            g.layer.clone(),
            serde_json::to_string(&g.kind).unwrap_or_default(),
            points,
            tie(g),
        )
    });

    BoardDump {
        format: FORMAT,
        source: Source {
            generator: format!("kicad-pcb {}", env!("CARGO_PKG_VERSION")),
            file: b.file_name.clone(),
            file_version: b.version,
        },
        board: Board {
            thickness: b.thickness,
            outline,
            layers,
            rules,
            net_classes,
        },
        nets,
        footprints,
        tracks,
        arcs,
        vias,
        zones,
        graphics,
    }
}
