//! Geometry. Footprint transforms, pad shapes to polygons, arcs to segments, outline chaining.
//!
//! Curves become segments with every vertex on the true curve and at most [`MAX_ERROR`] between a chord and
//! the curve. KiCad uses a coarser error (5 µm by default), so the two sides never share vertices on a curve;
//! the comparison with KiCad checks curved outlines by distance, not vertex by vertex.

use crate::dump::{PadShape, Point, Polygon};
use crate::model::{Footprint, Geom, Graphic, Pad, PadstackLayer, PtsItem};
use geo::{BooleanOps, Coord, LineString, MultiPolygon, Polygon as GPolygon};
use std::f64::consts::PI;

/// Largest gap between a chord and the curve it replaces, in nanometres.
pub const MAX_ERROR: f64 = 50.0;

pub type P = [f64; 2];

/// KiCad's rotation: a positive angle (degrees) turns counter-clockwise on screen, where y points down.
pub fn rotate(p: P, deg: f64) -> P {
    if deg == 0.0 {
        return p;
    }
    let (s, c) = deg.to_radians().sin_cos();
    [p[0] * c + p[1] * s, -p[0] * s + p[1] * c]
}

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}

pub fn fp(p: Point) -> P {
    [p[0] as f64, p[1] as f64]
}

pub fn ip(p: P) -> Point {
    [p[0].round() as i64, p[1].round() as i64]
}

/// A footprint-frame point in board coordinates. KiCad stores a flipped footprint's children already
/// mirrored, so a transform is rotation then translation, for both sides.
pub fn fp_to_board(f: &Footprint, local: Point) -> Point {
    ip(add(fp(f.position), rotate(fp(local), f.rotation)))
}

/// Segments for a sweep of `sweep` radians at `radius`, keeping the chord error under [`MAX_ERROR`].
fn segments(radius: f64, sweep: f64) -> usize {
    if radius <= MAX_ERROR {
        return 8;
    }
    let step = 2.0 * (1.0 - MAX_ERROR / radius).acos();
    ((sweep.abs() / step).ceil() as usize).max(2)
}

/// Points of a full circle (counter-clockwise in maths terms), every vertex on the circle.
pub fn circle(center: P, r: f64) -> Vec<P> {
    let n = segments(r, 2.0 * PI).max(8);
    (0..n)
        .map(|i| {
            let a = 2.0 * PI * i as f64 / n as f64;
            [center[0] + r * a.cos(), center[1] + r * a.sin()]
        })
        .collect()
}

/// The circle through three points: centre and radius, or `None` when they are in a line.
pub fn circle_through(a: P, b: P, c: P) -> Option<(P, f64)> {
    let d = 2.0 * (a[0] * (b[1] - c[1]) + b[0] * (c[1] - a[1]) + c[0] * (a[1] - b[1]));
    if d.abs() < 1e-9 {
        return None;
    }
    let sq = |p: P| p[0] * p[0] + p[1] * p[1];
    let ux = (sq(a) * (b[1] - c[1]) + sq(b) * (c[1] - a[1]) + sq(c) * (a[1] - b[1])) / d;
    let uy = (sq(a) * (c[0] - b[0]) + sq(b) * (a[0] - c[0]) + sq(c) * (b[0] - a[0])) / d;
    let r = ((a[0] - ux).powi(2) + (a[1] - uy).powi(2)).sqrt();
    Some(([ux, uy], r))
}

/// Points along the arc start → mid → end, start and end included.
pub fn arc_points(start: P, mid: P, end: P) -> Vec<P> {
    // A full circle stores start = end, with mid opposite them.
    let full = (start[0] - end[0]).hypot(start[1] - end[1]) < 1.0 && start != mid;
    let found = if full {
        let c = [(start[0] + mid[0]) / 2.0, (start[1] + mid[1]) / 2.0];
        Some((c, (start[0] - c[0]).hypot(start[1] - c[1])))
    } else {
        circle_through(start, mid, end)
    };
    let Some((c, r)) = found else {
        return vec![start, end];
    };
    let ang = |p: P| (p[1] - c[1]).atan2(p[0] - c[0]);
    let (a0, am, a1) = (ang(start), ang(mid), ang(end));
    let norm = |x: f64| x.rem_euclid(2.0 * PI);
    // Sweep from a0 to a1 in the direction that passes am.
    let ccw = norm(a1 - a0);
    let sweep = if norm(am - a0) <= ccw {
        ccw
    } else {
        ccw - 2.0 * PI
    };
    let sweep = if sweep == 0.0 { 2.0 * PI } else { sweep };
    let n = segments(r, sweep);
    let mut out = Vec::with_capacity(n + 1);
    out.push(start);
    for i in 1..n {
        let a = a0 + sweep * i as f64 / n as f64;
        out.push([c[0] + r * a.cos(), c[1] + r * a.sin()]);
    }
    out.push(end);
    out
}

/// A `(pts ...)` list as points, arcs turned into segments. No point is repeated where items join.
pub fn pts_points(items: &[PtsItem]) -> Vec<P> {
    let mut out: Vec<P> = Vec::new();
    for it in items {
        let new = match *it {
            PtsItem::Xy(p) => vec![fp(p)],
            PtsItem::Arc { start, mid, end } => arc_points(fp(start), fp(mid), fp(end)),
        };
        for p in new {
            if out.last() != Some(&p) {
                out.push(p);
            }
        }
    }
    if out.len() > 1 && out.first() == out.last() {
        out.pop();
    }
    out
}

/// A thick segment: the stadium around `a`–`b` with half-width `hw`.
pub fn stadium(a: P, b: P, hw: f64) -> Vec<P> {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let base = dy.atan2(dx);
    let half = |c: P, from: f64| -> Vec<P> {
        let n = segments(hw, PI);
        (0..=n)
            .map(|i| {
                let t = from + PI * i as f64 / n as f64;
                [c[0] + hw * t.cos(), c[1] + hw * t.sin()]
            })
            .collect()
    };
    let mut out = half(b, base - PI / 2.0);
    out.extend(half(a, base + PI / 2.0));
    out
}

/// A rectangle `[-w/2, w/2] × [-h/2, h/2]` with rounded corners of radius `r` and corners cut by `ch`
/// (`ch` > 0 only for the corners in `cut`: top_left, top_right, bottom_left, bottom_right).
fn round_chamfered_rect(w: f64, h: f64, r: f64, ch: f64, cut: &[String]) -> Vec<P> {
    let (hx, hy) = (w / 2.0, h / 2.0);
    // A listed corner is never rounded, even with a chamfer of 0 (KiCad then leaves it square).
    let has = |c: &str| cut.iter().any(|s| s == c);
    // Corners in order around the rectangle (screen: y down): top-left, top-right, bottom-right, bottom-left.
    let corners: [(P, &str, P, P); 4] = [
        ([-hx, -hy], "top_left", [0.0, 1.0], [1.0, 0.0]),
        ([hx, -hy], "top_right", [-1.0, 0.0], [0.0, 1.0]),
        ([hx, hy], "bottom_right", [0.0, -1.0], [-1.0, 0.0]),
        ([-hx, hy], "bottom_left", [1.0, 0.0], [0.0, -1.0]),
    ];
    let mut out = Vec::new();
    for (c, name, into_from, into_to) in corners {
        // `into_from`: direction from the corner back along the incoming edge; `into_to`: along the outgoing edge.
        if has(name) {
            let a = [c[0] + into_from[0] * ch, c[1] + into_from[1] * ch];
            let b = [c[0] + into_to[0] * ch, c[1] + into_to[1] * ch];
            // KiCad cuts a chamfered corner straight; only the other corners are rounded.
            out.push(a);
            if ch > 0.0 {
                out.push(b);
            }
        } else if r > 0.0 {
            out.extend(round_corner(c, into_from, into_to, r));
        } else {
            out.push(c);
        }
    }
    out
}

/// The arc that rounds the corner at `c` between the edge arriving along -`from` and leaving along `to`.
fn round_corner(c: P, from: P, to: P, r: f64) -> Vec<P> {
    let unit = |v: P| {
        let l = (v[0] * v[0] + v[1] * v[1]).sqrt();
        [v[0] / l, v[1] / l]
    };
    let (u, v) = (unit(from), unit(to));
    let cosang = (u[0] * v[0] + u[1] * v[1]).clamp(-1.0, 1.0);
    let ang = cosang.acos(); // interior angle
    if ang < 1e-9 || (PI - ang) < 1e-9 {
        return vec![c];
    }
    let t = r / (ang / 2.0).tan(); // distance from corner to tangent points
    let p0 = [c[0] + u[0] * t, c[1] + u[1] * t];
    let p1 = [c[0] + v[0] * t, c[1] + v[1] * t];
    let bis = unit([u[0] + v[0], u[1] + v[1]]);
    let d = r / (ang / 2.0).sin();
    let center = [c[0] + bis[0] * d, c[1] + bis[1] * d];
    let mid = [center[0] - bis[0] * r, center[1] - bis[1] * r];
    arc_points(p0, mid, p1)
}

/// A pad shape's outline in the pad's own frame (centred on the shape, not rotated).
#[derive(Clone)]
struct ShapeParams<'a> {
    shape: PadShape,
    size: Point,
    rratio: Option<f64>,
    chamfer_ratio: Option<f64>,
    chamfer: &'a [String],
    rect_delta: Option<Point>,
    anchor: Option<PadShape>,
    primitives: &'a [Graphic],
}

fn basic_shape(s: &ShapeParams) -> Vec<P> {
    // A padstack layer may hold a negative size; KiCad's outline then collapses to a line.
    let (w, h) = ((s.size[0] as f64).max(0.0), (s.size[1] as f64).max(0.0));
    let min = w.min(h);
    match s.shape {
        PadShape::Circle => circle([0.0, 0.0], w / 2.0),
        PadShape::Rect => round_chamfered_rect(w, h, 0.0, 0.0, &[]),
        PadShape::Oval => {
            if (w - h).abs() < 1.0 {
                circle([0.0, 0.0], w / 2.0)
            } else if w > h {
                let d = (w - h) / 2.0;
                stadium([-d, 0.0], [d, 0.0], h / 2.0)
            } else {
                let d = (h - w) / 2.0;
                stadium([0.0, -d], [0.0, d], w / 2.0)
            }
        }
        PadShape::Roundrect => {
            let r = s.rratio.unwrap_or(0.25).min(0.5) * min;
            round_chamfered_rect(w, h, r, 0.0, &[])
        }
        PadShape::ChamferedRect => {
            let r = s.rratio.unwrap_or(0.0).min(0.5) * min;
            let ch = s.chamfer_ratio.unwrap_or(0.2).min(0.5) * min;
            round_chamfered_rect(w, h, r, ch, s.chamfer)
        }
        PadShape::Trapezoid => {
            let (hx, hy) = (w / 2.0, h / 2.0);
            let d = s.rect_delta.unwrap_or([0, 0]);
            let (dx, dy) = (d[0] as f64 / 2.0, d[1] as f64 / 2.0);
            vec![
                [-hx - dy, hy + dx],
                [-hx + dy, -hy - dx],
                [hx - dy, -hy + dx],
                [hx + dy, hy - dx],
            ]
        }
        PadShape::Custom => match s.anchor.unwrap_or(PadShape::Circle) {
            PadShape::Rect => round_chamfered_rect(w, h, 0.0, 0.0, &[]),
            _ => circle([0.0, 0.0], w / 2.0),
        },
    }
}

fn to_geo(pts: &[P]) -> GPolygon<f64> {
    let mut v: Vec<Coord<f64>> = pts.iter().map(|p| Coord { x: p[0], y: p[1] }).collect();
    if let Some(f) = v.first().copied() {
        v.push(f);
    }
    GPolygon::new(LineString::new(v), vec![])
}

fn ring(ls: &LineString<f64>) -> Vec<P> {
    let mut v: Vec<P> = ls.coords().map(|c| [c.x, c.y]).collect();
    if v.len() > 1 && v.first() == v.last() {
        v.pop();
    }
    v
}

fn union_all(polys: Vec<MultiPolygon<f64>>) -> MultiPolygon<f64> {
    let mut acc = MultiPolygon::new(vec![]);
    for p in polys {
        acc = if acc.0.is_empty() { p } else { acc.union(&p) };
    }
    acc
}

/// Filled outline of one pad primitive (pad frame): a polygon, circle, line, arc or rectangle, with its
/// stroke width added.
fn primitive(g: &Graphic) -> MultiPolygon<f64> {
    let w = g.width.unwrap_or(0) as f64;
    let hw = w / 2.0;
    let filled = g.filled.unwrap_or(false);
    let stroke = |pts: &[P], closed: bool| -> Vec<MultiPolygon<f64>> {
        if hw <= 0.0 {
            return vec![];
        }
        let n = pts.len();
        let last = if closed { n } else { n.saturating_sub(1) };
        (0..last)
            .map(|i| MultiPolygon::new(vec![to_geo(&stadium(pts[i], pts[(i + 1) % n], hw))]))
            .collect()
    };
    let mut parts = Vec::new();
    match &g.geom {
        Geom::Poly(items) => {
            let pts = pts_points(items);
            if pts.len() >= 3 {
                parts.push(MultiPolygon::new(vec![to_geo(&pts)]));
            }
            parts.extend(stroke(&pts, true));
        }
        Geom::Circle { center, end } => {
            let c = fp(*center);
            let r = ((end[0] - center[0]) as f64).hypot((end[1] - center[1]) as f64);
            if filled || r <= hw {
                parts.push(MultiPolygon::new(vec![to_geo(&circle(c, r + hw))]));
            } else if hw > 0.0 {
                let outer = MultiPolygon::new(vec![to_geo(&circle(c, r + hw))]);
                let inner = MultiPolygon::new(vec![to_geo(&circle(c, r - hw))]);
                parts.push(outer.difference(&inner));
            }
        }
        Geom::Line { start, end } => parts.extend(stroke(&[fp(*start), fp(*end)], false)),
        Geom::Arc { start, mid, end } => {
            parts.extend(stroke(&arc_points(fp(*start), fp(*mid), fp(*end)), false))
        }
        Geom::Rect { start, end } => {
            let (a, b) = (fp(*start), fp(*end));
            let pts = vec![a, [b[0], a[1]], b, [a[0], b[1]]];
            if filled {
                parts.push(MultiPolygon::new(vec![to_geo(&pts)]));
            }
            parts.extend(stroke(&pts, true));
        }
        Geom::Bezier(_) | Geom::Text { .. } | Geom::Other(_) => {}
    }
    union_all(parts)
}

/// The shape parameters a pad uses on one copper layer, padstack overrides applied.
fn params_for<'a>(pad: &'a Pad, layer: &str) -> (ShapeParams<'a>, Option<Point>) {
    let base = ShapeParams {
        shape: pad.shape,
        size: pad.size,
        rratio: pad.roundrect_ratio,
        chamfer_ratio: pad.chamfer_ratio,
        chamfer: &pad.chamfer,
        rect_delta: pad.rect_delta,
        anchor: pad.anchor,
        primitives: &pad.primitives,
    };
    let key: Option<&PadstackLayer> = match pad.padstack_mode.as_deref() {
        Some("front_inner_back") if layer == "B.Cu" => {
            pad.padstack.iter().find(|l| l.layer == "B.Cu")
        }
        Some("front_inner_back") if layer != "F.Cu" => {
            pad.padstack.iter().find(|l| l.layer == "Inner")
        }
        Some("custom") => pad.padstack.iter().find(|l| l.layer == layer),
        _ => None,
    };
    match key {
        None => (base, pad.offset),
        Some(l) => (
            ShapeParams {
                shape: l.shape.unwrap_or(base.shape),
                size: l.size.unwrap_or(base.size),
                rratio: l.roundrect_ratio.or(base.rratio),
                chamfer_ratio: l.chamfer_ratio.or(base.chamfer_ratio),
                chamfer: if l.chamfer.is_empty() {
                    base.chamfer
                } else {
                    &l.chamfer
                },
                rect_delta: l.rect_delta.or(base.rect_delta),
                anchor: l.anchor.or(base.anchor),
                primitives: if l.primitives.is_empty() {
                    base.primitives
                } else {
                    &l.primitives
                },
            },
            l.offset.or(pad.offset),
        ),
    }
}

/// The pad's absolute position on the board.
pub fn pad_position(f: &Footprint, pad: &Pad) -> Point {
    fp_to_board(f, pad.local)
}

/// The pad's copper outline on `layer`, in board coordinates (KiCad: `GetEffectivePolygon`).
pub fn pad_polygons(f: &Footprint, pad: &Pad, layer: &str) -> Vec<Polygon> {
    let (s, offset) = params_for(pad, layer);
    let mut parts = vec![MultiPolygon::new(vec![to_geo(&basic_shape(&s))])];
    if s.shape == PadShape::Custom {
        parts.extend(s.primitives.iter().map(primitive));
    }
    let shape = if parts.len() == 1 {
        parts.pop().unwrap()
    } else {
        union_all(parts)
    };
    let centre = add(
        fp(pad_position(f, pad)),
        rotate(fp(offset.unwrap_or([0, 0])), pad.rotation),
    );
    let place = |p: P| ip(add(centre, rotate(p, pad.rotation)));
    let placed = |r: Vec<P>| -> Vec<Point> {
        let mut v: Vec<Point> = r.into_iter().map(place).collect();
        v.dedup();
        if v.len() > 1 && v.first() == v.last() {
            v.pop();
        }
        v
    };
    shape
        .0
        .iter()
        .map(|g| Polygon {
            outer: placed(ring(g.exterior())),
            holes: g.interiors().iter().map(|h| placed(ring(h))).collect(),
        })
        .filter(|p| p.outer.len() >= 2)
        .collect()
}

/// Grows polygons by `d` with round corners and merges what then overlaps (KiCad's
/// `SHAPE_POLY_SET::InflateWithLinkedHoles` with `ROUND_ALL_CORNERS`). A fractured polygon (holes joined to the
/// outline by zero-width cuts) comes back with real holes: the cuts close as the polygon grows.
pub fn inflate_round(polys: &[Polygon], d: f64) -> Vec<Polygon> {
    use geo::algorithm::buffer::{BufferStyle, LineJoin};
    use geo::Buffer;
    if d <= 0.0 || polys.is_empty() {
        return polys.to_vec();
    }
    let geo_ring = |r: &[Point]| {
        let mut v: Vec<Coord<f64>> = r
            .iter()
            .map(|p| Coord {
                x: p[0] as f64,
                y: p[1] as f64,
            })
            .collect();
        if let Some(f) = v.first().copied() {
            v.push(f);
        }
        LineString::new(v)
    };
    let mp = MultiPolygon::new(
        polys
            .iter()
            .map(|p| {
                GPolygon::new(
                    geo_ring(&p.outer),
                    p.holes.iter().map(|h| geo_ring(h)).collect(),
                )
            })
            .collect(),
    );
    // Round corners in steps whose chord stays within 0.25 µm of the true arc.
    let step = 2.0 * (1.0 - 250.0 / d).max(-1.0).acos();
    let grown =
        mp.buffer_with_style(BufferStyle::new(d).line_join(LineJoin::Round(step.max(0.01))));
    let back = |r: &LineString<f64>| -> Vec<Point> {
        let mut v: Vec<Point> = ring(r).into_iter().map(ip).collect();
        v.dedup();
        v
    };
    grown
        .0
        .iter()
        .map(|g| Polygon {
            outer: back(g.exterior()),
            holes: g.interiors().iter().map(back).collect(),
        })
        .filter(|p| p.outer.len() >= 3)
        .collect()
}

fn to_multi(polys: &[Polygon]) -> MultiPolygon<f64> {
    let r = |v: &[Point]| {
        to_geo(&v.iter().map(|q| fp(*q)).collect::<Vec<_>>())
            .exterior()
            .clone()
    };
    MultiPolygon::new(
        polys
            .iter()
            .filter(|p| p.outer.len() >= 3)
            .map(|p| GPolygon::new(r(&p.outer), p.holes.iter().map(|h| r(h)).collect()))
            .collect(),
    )
}

fn from_multi(m: &MultiPolygon<f64>) -> Vec<Polygon> {
    m.0.iter()
        .map(|g| Polygon {
            outer: ring(g.exterior()).into_iter().map(ip).collect(),
            holes: g
                .interiors()
                .iter()
                .map(|h| ring(h).into_iter().map(ip).collect())
                .collect(),
        })
        .collect()
}

/// `a` minus the union of `b`.
pub fn subtract(a: &[Polygon], b: &[Polygon]) -> Vec<Polygon> {
    from_multi(&to_multi(a).difference(&to_multi(b)))
}

/// Whether the areas of `a` and `b` share any part.
pub fn overlaps(a: &[Polygon], b: &[Polygon]) -> bool {
    !to_multi(a).intersection(&to_multi(b)).0.is_empty()
}

// ---------------------------------------------------------------- outlines from drawings

/// One drawn edge, in board coordinates, as a list of points (a closed shape repeats nothing). An arc keeps
/// its three points, because KiCad redraws it from wherever the chain reaches it.
pub enum Edge {
    Open(Vec<P>),
    Arc([P; 3]),
    Closed(Vec<P>),
}

impl Edge {
    /// The points the edge is drawn through.
    pub fn points(self) -> Vec<P> {
        match self {
            Edge::Open(p) | Edge::Closed(p) => p,
            Edge::Arc([a, m, b]) => arc_points(a, m, b),
        }
    }
}

/// A drawing's edge for outline building (Edge.Cuts, courtyards). `place` maps the drawing's frame to the
/// board. Text and dimensions give nothing.
pub fn edge(g: &Graphic, place: &dyn Fn(Point) -> Point) -> Option<Edge> {
    if g.head.ends_with("text_box") || g.head == "image" || g.head == "dimension" {
        return None;
    }
    let pl = |p: Point| fp(place(p));
    Some(match &g.geom {
        Geom::Line { start, end } => Edge::Open(vec![pl(*start), pl(*end)]),
        Geom::Arc { start, mid, end } => Edge::Arc([pl(*start), pl(*mid), pl(*end)]),
        Geom::Circle { center, end } => {
            let r = ((end[0] - center[0]) as f64).hypot((end[1] - center[1]) as f64);
            Edge::Closed(circle(pl(*center), r))
        }
        Geom::Rect { start, end } if g.radius.is_some() => {
            // A rounded rectangle: built around its centre in the drawing's frame, then placed.
            let (a, b) = (fp(*start), fp(*end));
            let (w, h) = ((b[0] - a[0]).abs(), (b[1] - a[1]).abs());
            let c = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let r = (g.radius.unwrap_or(0) as f64).min(w / 2.0).min(h / 2.0);
            let pts = round_chamfered_rect(w, h, r, 0.0, &[]);
            Edge::Closed(
                pts.into_iter()
                    .map(|p| pl(ip([c[0] + p[0], c[1] + p[1]])))
                    .collect(),
            )
        }
        Geom::Rect { start, end } => {
            let (a, b) = (*start, *end);
            Edge::Closed(vec![pl(a), pl([b[0], a[1]]), pl(b), pl([a[0], b[1]])])
        }
        Geom::Poly(items) => {
            let placed: Vec<PtsItem> = items
                .iter()
                .map(|i| match *i {
                    PtsItem::Xy(p) => PtsItem::Xy(place(p)),
                    PtsItem::Arc { start, mid, end } => PtsItem::Arc {
                        start: place(start),
                        mid: place(mid),
                        end: place(end),
                    },
                })
                .collect();
            Edge::Closed(pts_points(&placed))
        }
        Geom::Bezier(c) => {
            let c: Vec<P> = c.iter().map(|p| pl(*p)).collect();
            let n = 64;
            Edge::Open(
                (0..=n)
                    .map(|i| {
                        let t = i as f64 / n as f64;
                        let u = 1.0 - t;
                        let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                        [
                            w[0] * c[0][0] + w[1] * c[1][0] + w[2] * c[2][0] + w[3] * c[3][0],
                            w[0] * c[0][1] + w[1] * c[1][1] + w[2] * c[2][1] + w[3] * c[3][1],
                        ]
                    })
                    .collect(),
            )
        }
        Geom::Text { .. } | Geom::Other(_) => return None,
    })
}

/// An arc's points as the outline chaining draws it (`SHAPE_ARC::ConvertToPolyline`): an arc whose mid point
/// lies within half of KiCad's chord error (5 µm) of its chord, or whose radius is below that half, is drawn as
/// that chord.
fn chain_arc(a: P, mid: P, b: P) -> Vec<P> {
    let tiny = circle_through(a, mid, b).is_some_and(|(_, r)| r < 2_500.0);
    if tiny || seg_dist(mid, a, b) < 2_500.0 {
        vec![a, b]
    } else {
        arc_points(a, mid, b)
    }
}

/// Chain edges into closed loops (ends within `tol` nm join), then nest loops: a loop inside another is a
/// hole of it. Open chains that do not close are dropped; the second value says whether any were.
///
/// The chaining is KiCad 10's (`doConvertOutlineToPolygon`): seed with the first unused open drawing in list
/// order, extend from its end and then from its start, each time with the drawing whose end point lies nearest
/// (within `tol`; ties go to the earlier end point). The loop then starts at the first drawing's free end. A
/// segment adds only its far end, so a small gap is bridged straight; an arc is redrawn from where the loop
/// reached it. When the loop's end comes back within `tol` of its start, its last point moves onto the start.
pub fn build_outlines(edges: Vec<Edge>, tol: f64) -> (Vec<Polygon>, bool) {
    enum Open {
        Pts(Vec<P>),
        Arc(P),
    }
    struct Shape {
        start: P,
        end: P,
        kind: Open,
    }
    let mut loops: Vec<Vec<P>> = Vec::new();
    let mut shapes: Vec<Shape> = Vec::new();
    for e in edges {
        match e {
            Edge::Closed(p) if p.len() >= 3 => loops.push(p),
            Edge::Closed(_) => {}
            Edge::Open(p) if p.len() >= 2 => shapes.push(Shape {
                start: p[0],
                end: *p.last().unwrap(),
                kind: Open::Pts(p),
            }),
            Edge::Open(_) => {}
            Edge::Arc([a, m, b]) => shapes.push(Shape {
                start: a,
                end: b,
                kind: Open::Arc(m),
            }),
        }
    }
    let d2 = |a: P, b: P| (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2);
    let tol2 = tol * tol;
    let close_enough = |a: P, b: P| d2(a, b) <= tol2;
    let closer_to_first = |r: P, a: P, b: P| d2(r, a) < d2(r, b);
    let mut used = vec![false; shapes.len()];
    let mut broken = false;
    for seed in 0..shapes.len() {
        if used[seed] {
            continue;
        }
        used[seed] = true;
        let mut chain = std::collections::VecDeque::from([seed]);
        let (mut front, mut back) = (shapes[seed].start, shapes[seed].end);
        let mut closed = false;
        for forward in [true, false] {
            if closed {
                break;
            }
            let mut curr = if forward {
                *chain.back().unwrap()
            } else {
                *chain.front().unwrap()
            };
            let mut prev = if forward { back } else { front };
            loop {
                // The nearest unused end point within `tol` (nanoflann's radius search: strictly inside).
                let next = (0..shapes.len())
                    .flat_map(|i| [(i, 0usize, shapes[i].start), (i, 1, shapes[i].end)])
                    .filter(|&(i, _, q)| i != curr && !used[i] && d2(q, prev) < tol2)
                    .min_by(|a, b| {
                        d2(a.2, prev)
                            .total_cmp(&d2(b.2, prev))
                            .then((a.0 * 2 + a.1).cmp(&(b.0 * 2 + b.1)))
                    })
                    .map(|(i, _, _)| i);
                if let Some(n) = next {
                    used[n] = true;
                    if forward {
                        chain.push_back(n);
                    } else {
                        chain.push_front(n);
                    }
                    let s = &shapes[n];
                    prev = if closer_to_first(prev, s.start, s.end) {
                        s.end
                    } else {
                        s.start
                    };
                    curr = n;
                    continue;
                }
                let chain_pt = if forward { front } else { back };
                if chain.len() > 1 && close_enough(prev, chain_pt) {
                    closed = true;
                }
                if forward {
                    back = prev;
                } else {
                    front = prev;
                }
                break;
            }
        }
        // Build the loop.
        let first = &shapes[chain[0]];
        let start = if chain.len() > 1 {
            let second = &shapes[chain[1]];
            let gap = |q: P| d2(q, second.start).min(d2(q, second.end));
            if gap(first.start) <= gap(first.end) {
                first.end
            } else {
                first.start
            }
        } else {
            first.start
        };
        let mut contour = vec![start];
        let mut prev = start;
        for &i in &chain {
            let s = &shapes[i];
            match &s.kind {
                Open::Pts(p) if p.len() == 2 => {
                    let next = if closer_to_first(prev, s.start, s.end) {
                        s.end
                    } else {
                        s.start
                    };
                    contour.push(next);
                    prev = next;
                }
                Open::Pts(p) => {
                    let (next, pts): (P, Vec<P>) = if closer_to_first(prev, s.start, s.end) {
                        (s.end, p.clone())
                    } else {
                        (s.start, p.iter().rev().copied().collect())
                    };
                    for q in pts {
                        if q != prev {
                            contour.push(q);
                            prev = q;
                        }
                    }
                    prev = next;
                }
                Open::Arc(mid) => {
                    if !close_enough(prev, s.start) && !close_enough(prev, s.end) {
                        continue;
                    }
                    let far = if closer_to_first(prev, s.end, s.start) {
                        s.start
                    } else {
                        s.end
                    };
                    contour.extend(chain_arc(prev, *mid, far).into_iter().skip(1));
                    prev = far;
                }
            }
        }
        let (c0, cl) = (contour[0], *contour.last().unwrap());
        if !close_enough(c0, cl) {
            broken = true;
            continue;
        }
        // Polygons without arcs (`ClearArcs`): only the last point moves, even when it ends an arc.
        if c0 != cl && contour.len() > 2 {
            *contour.last_mut().unwrap() = c0;
        }
        // The ring repeats no point: the closing point is the start.
        if contour.len() > 1 && contour.last() == Some(&c0) {
            contour.pop();
        }
        contour.dedup();
        // A loop of two points (a lone short drawing whose ends meet within `tol`) is kept: KiCad keeps it too,
        // and its two edges, one the reverse of the other, then fail KiCad's self-intersection check.
        if contour.len() >= 2 {
            loops.push(contour);
        }
    }
    // KiCad's hierarchy (`buildContourHierarchy`): a loop's parents are the loops that hold its first point.
    // An even count makes an outline, an odd count a hole of its innermost parent.
    let n = loops.len();
    let parents: Vec<Vec<usize>> = (0..n)
        .map(|i| {
            (0..n)
                .filter(|&j| j != i && point_inside(loops[i][0], &loops[j]))
                .collect()
        })
        .collect();
    let crossing: Vec<bool> = (0..n)
        .map(|i| (0..n).any(|j| j != i && rings_meet(&loops[i], &loops[j])))
        .collect();
    let as_poly = |l: &Vec<P>| Polygon {
        outer: l.iter().map(|p| ip(*p)).collect(),
        holes: vec![],
    };
    // A nested loop that crosses another is a cut-out wall: it is not an outline, whatever its parent count.
    let mut out: Vec<(usize, Polygon)> = (0..n)
        .filter(|&i| parents[i].len().is_multiple_of(2) && !(crossing[i] && !parents[i].is_empty()))
        .map(|i| (i, as_poly(&loops[i])))
        .collect();
    if !crossing.iter().any(|c| *c) {
        for i in 0..n {
            if parents[i].len() % 2 == 1 {
                let direct = parents[i]
                    .iter()
                    .find(|&&j| parents[j].len() + 1 == parents[i].len());
                if let Some((_, poly)) = direct.and_then(|j| out.iter_mut().find(|(k, _)| k == j)) {
                    poly.holes.push(loops[i].iter().map(|p| ip(*p)).collect());
                }
            }
        }
    } else {
        // Loops that cross (`addHolesToPolygon`, its malformed branch): nested loops with an odd parent count, or
        // that cross, are cut from the outlines; nested loops with an even count are added back.
        let to_mp = |idx: Vec<usize>| {
            union_all(
                idx.into_iter()
                    .map(|i| MultiPolygon::new(vec![to_geo(&loops[i])]))
                    .collect(),
            )
        };
        let nested = |odd: bool| -> Vec<usize> {
            (0..n)
                .filter(|&i| !parents[i].is_empty())
                .filter(|&i| (parents[i].len() % 2 == 1 || crossing[i]) == odd)
                .collect()
        };
        let (cuts, islands) = (nested(true), nested(false));
        if !cuts.is_empty() || !islands.is_empty() {
            let mut shape = to_mp(out.iter().map(|(i, _)| *i).collect());
            if !cuts.is_empty() {
                shape = shape.difference(&to_mp(cuts));
            }
            if !islands.is_empty() {
                shape = shape.union(&to_mp(islands));
            }
            out = shape
                .0
                .iter()
                .map(|g| {
                    (
                        usize::MAX,
                        Polygon {
                            outer: ring(g.exterior()).into_iter().map(ip).collect(),
                            holes: g
                                .interiors()
                                .iter()
                                .map(|h| ring(h).into_iter().map(ip).collect())
                                .collect(),
                        },
                    )
                })
                .collect();
        }
    }
    // A hole that met its outline would have made the loops crossing, so every hole here lies inside it.
    let polys: Vec<Polygon> = out.into_iter().map(|(_, p)| p).collect();
    (polys, broken)
}

/// Whether two closed rings share any point, as KiCad's `findCrossingContours` asks
/// (`SHAPE_LINE_CHAIN::Intersect` with `aExcludeColinearAndTouching`: that flag only skips the collinear
/// bookkeeping, and `SEG::Intersect` still reports touching ends and collinear overlap).
fn rings_meet(a: &[P], b: &[P]) -> bool {
    let bbox = |r: &[P]| {
        r.iter()
            .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |m, p| {
                [
                    m[0].min(p[0]),
                    m[1].min(p[1]),
                    m[2].max(p[0]),
                    m[3].max(p[1]),
                ]
            })
    };
    let (ba, bb) = (bbox(a), bbox(b));
    if ba[2] < bb[0] || bb[2] < ba[0] || ba[3] < bb[1] || bb[3] < ba[1] {
        return false;
    }
    let (na, nb) = (a.len(), b.len());
    (0..na).any(|i| {
        let (p1, p2) = (a[i], a[(i + 1) % na]);
        (0..nb).any(|j| segs_meet(p1, p2, b[j], b[(j + 1) % nb]))
    })
}

/// Whether two segments share any point, ends and collinear overlap included (`SEG::intersects` with
/// `aIgnoreEndpoints` false).
fn segs_meet(p1: P, p2: P, q1: P, q2: P) -> bool {
    if p1[0].max(p2[0]) < q1[0].min(q2[0])
        || q1[0].max(q2[0]) < p1[0].min(p2[0])
        || p1[1].max(p2[1]) < q1[1].min(q2[1])
        || q1[1].max(q2[1]) < p1[1].min(p2[1])
    {
        return false;
    }
    let cross = |o: P, p: P, q: P| (p[0] - o[0]) * (q[1] - o[1]) - (p[1] - o[1]) * (q[0] - o[0]);
    let (d1, d2) = (cross(q1, q2, p1), cross(q1, q2, p2));
    let (d3, d4) = (cross(p1, p2, q1), cross(p1, p2, q2));
    if d1 == 0.0 && d2 == 0.0 {
        // Collinear (or a point): the boxes already overlap, so the segments do.
        return d3 == 0.0 && d4 == 0.0;
    }
    (d1.signum() * d2.signum() <= 0.0) && (d3.signum() * d4.signum() <= 0.0)
}

/// Move every edge of a closed ring `d` toward the inside of the ring (negative `d`: outward), with mitred
/// corners. Enough for the small deflation KiCad gives courtyards; not a general polygon offset.
pub fn offset_ring(ring: &[Point], d: f64) -> Vec<Point> {
    let n = ring.len();
    if n < 3 {
        return ring.to_vec();
    }
    let p: Vec<P> = ring.iter().map(|q| fp(*q)).collect();
    let area: f64 = (0..n)
        .map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1])
        .sum();
    // Inward normal of edge a→b: for a ring with positive area (counter-clockwise with y up), the left side.
    let sign = if area > 0.0 { 1.0 } else { -1.0 };
    let normal = |a: P, b: P| {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let l = dx.hypot(dy).max(1e-12);
        [-dy / l * sign, dx / l * sign]
    };
    (0..n)
        .map(|i| {
            let (a, b, c) = (p[(i + n - 1) % n], p[i], p[(i + 1) % n]);
            let (n1, n2) = (normal(a, b), normal(b, c));
            let k = 1.0 + n1[0] * n2[0] + n1[1] * n2[1];
            let m = if k.abs() < 1e-9 {
                n1
            } else {
                [(n1[0] + n2[0]) / k, (n1[1] + n2[1]) / k]
            };
            ip([b[0] + d * m[0], b[1] + d * m[1]])
        })
        .collect()
}

/// KiCad's last test on a converted outline (`checkSelfIntersections` in `convert_shape_list_to_polygon.cpp`):
/// two edges of the outlines and holes that are the same, or that meet anywhere but at shared end points,
/// make the conversion fail (a courtyard then stays as built, not shrunk). Its scan is reproduced as it is:
/// edges sorted by their lexicographically smaller end, and the inner loop stops at the first edge whose start
/// is farther from the origin than the current edge's end (KiCad compares vectors by length there).
pub fn kicad_self_intersects(polys: &[Polygon]) -> bool {
    type V = [i64; 2];
    let mut segs: Vec<(V, V)> = Vec::new();
    for p in polys {
        for r in std::iter::once(&p.outer).chain(p.holes.iter()) {
            let n = r.len();
            for i in 0..n {
                let (a, b) = (r[i], r[(i + 1) % n]);
                segs.push(if a > b { (b, a) } else { (a, b) });
            }
        }
    }
    segs.sort();
    let norm = |v: V| (v[0] as i128) * (v[0] as i128) + (v[1] as i128) * (v[1] as i128);
    for i in 0..segs.len() {
        for j in i + 1..segs.len() {
            let (s1, s2) = (segs[i], segs[j]);
            if norm(s2.0) > norm(s1.1) {
                break;
            }
            if s1 == s2 || seg_intersects_ignoring_ends(s1, s2) {
                return true;
            }
        }
    }
    false
}

/// `SEG::intersects(aSeg, aIgnoreEndpoints = true)` from KiCad 10.
fn seg_intersects_ignoring_ends(s1: ([i64; 2], [i64; 2]), s2: ([i64; 2], [i64; 2])) -> bool {
    let ((a, b), (c, d)) = (s1, s2);
    let (minx1, maxx1, miny1, maxy1) = (
        a[0].min(b[0]),
        a[0].max(b[0]),
        a[1].min(b[1]),
        a[1].max(b[1]),
    );
    let (minx2, maxx2, miny2, maxy2) = (
        c[0].min(d[0]),
        c[0].max(d[0]),
        c[1].min(d[1]),
        c[1].max(d[1]),
    );
    if maxx1 < minx2 || maxx2 < minx1 || maxy1 < miny2 || maxy2 < miny1 {
        return false;
    }
    let cross = |u: [i128; 2], v: [i128; 2]| u[0] * v[1] - u[1] * v[0];
    let dir1 = [(b[0] - a[0]) as i128, (b[1] - a[1]) as i128];
    let dir2 = [(d[0] - c[0]) as i128, (d[1] - c[1]) as i128];
    let off = [(c[0] - a[0]) as i128, (c[1] - a[1]) as i128];
    let det = cross(dir2, dir1);
    if det == 0 {
        if cross(dir1, off) != 0 {
            return false;
        }
        // Collinear: overlap on the axis of the larger extent; touching at one shared end point does not count.
        let x_axis = dir1[0].abs() >= dir1[1].abs();
        let k = if x_axis { 0 } else { 1 };
        let (s1min, s1max) = (a[k].min(b[k]), a[k].max(b[k]));
        let (s2min, s2max) = (c[k].min(d[k]), c[k].max(d[k]));
        if !(s1max >= s2min && s2max >= s1min) {
            return false;
        }
        let (os, oe) = (s1min.max(s2min), s1max.min(s2max));
        if os == oe && (os == s1min || os == s1max) && (os == s2min || os == s2max) {
            return false;
        }
        return true;
    }
    let p2 = cross(dir2, off);
    let p1 = cross(dir1, off);
    let outside = if det > 0 {
        p1 < 0 || p1 > det || p2 < 0 || p2 > det
    } else {
        p1 > 0 || p1 < det || p2 > 0 || p2 < det
    };
    if outside {
        return false;
    }
    !((p1 == 0 || p1 == det) && (p2 == 0 || p2 == det))
}

/// KiCad's point-in-ring test (`SHAPE_LINE_CHAIN_BASE::PointInside`, accuracy 0), which decides whether a
/// drawn loop nests in another: a point on an edge counts as inside on some sides (`>=` on y) and outside on
/// others, the way KiCad's crossing rule falls.
pub fn point_inside(p: P, ring: &[P]) -> bool {
    let n = ring.len();
    if n < 3 {
        return false;
    }
    let mut c = false;
    for i in 0..n {
        let (a, b) = (ring[i], ring[(i + 1) % n]);
        let dy = b[1] - a[1];
        if dy == 0.0 {
            continue;
        }
        let d = ((b[0] - a[0]) * (p[1] - a[1]) / dy).round();
        if (a[1] >= p[1]) != (b[1] >= p[1]) && p[0] - a[0] < d {
            c = !c;
        }
    }
    c
}

/// Point in polygon (even-odd).
pub fn inside(p: P, poly: &[P]) -> bool {
    let mut c = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            c = !c;
        }
    }
    c
}

// ---------------------------------------------------------------- comparison

fn seg_dist(p: P, a: P, b: P) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 {
        0.0
    } else {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
    };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

fn rings(polys: &[Polygon]) -> Vec<Vec<P>> {
    polys
        .iter()
        .flat_map(|p| std::iter::once(&p.outer).chain(p.holes.iter()))
        .map(|r| r.iter().map(|q| fp(*q)).collect())
        .collect()
}

/// The largest distance from a vertex of `a` to the boundary of `b` (one-sided Hausdorff on vertices).
pub fn max_vertex_distance(a: &[Polygon], b: &[Polygon]) -> f64 {
    let rb = rings(b);
    let boxes: Vec<[f64; 4]> = rb
        .iter()
        .map(|r| {
            r.iter()
                .fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |m, p| {
                    [
                        m[0].min(p[0]),
                        m[1].min(p[1]),
                        m[2].max(p[0]),
                        m[3].max(p[1]),
                    ]
                })
        })
        .collect();
    let mut worst: f64 = 0.0;
    for r in rings(a) {
        for p in r {
            let mut best = f64::INFINITY;
            for (q, bx) in rb.iter().zip(&boxes) {
                let dx = (bx[0] - p[0]).max(p[0] - bx[2]).max(0.0);
                let dy = (bx[1] - p[1]).max(p[1] - bx[3]).max(0.0);
                if dx.hypot(dy) >= best {
                    continue;
                }
                for i in 0..q.len() {
                    best = best.min(seg_dist(p, q[i], q[(i + 1) % q.len()]));
                }
            }
            worst = worst.max(best);
        }
    }
    worst
}

/// The test for curved outlines against KiCad's: every vertex of each side lies within `tol` plus KiCad's chord
/// error `kicad_error` of the other side's boundary. Ours is finer, so our vertices may sit up to one chord
/// error outside KiCad's chords; KiCad's vertices sit on the curve, except where KiCad's boolean union cuts
/// two coarse outlines, which can be up to one chord error inside the true curve.
pub fn outlines_match(
    ours: &[Polygon],
    kicad: &[Polygon],
    tol: f64,
    kicad_error: f64,
) -> Result<(), String> {
    if ours == kicad {
        return Ok(());
    }
    if ours.len() != kicad.len() {
        return Err(format!(
            "{} polygons, KiCad has {}",
            ours.len(),
            kicad.len()
        ));
    }
    let k2o = max_vertex_distance(kicad, ours);
    if k2o > tol + kicad_error {
        return Err(format!("a KiCad vertex is {k2o:.0} nm from our outline"));
    }
    let o2k = max_vertex_distance(ours, kicad);
    if o2k > tol + kicad_error {
        return Err(format!(
            "one of our vertices is {o2k:.0} nm from KiCad's outline"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_matches_kicad() {
        // KiCad: (1, 0) turned by +90° is (0, -1) (up on screen).
        let r = rotate([1.0, 0.0], 90.0);
        assert!((r[0]).abs() < 1e-12 && (r[1] + 1.0).abs() < 1e-12);
    }

    #[test]
    fn arcs_hit_the_three_points() {
        let pts = arc_points([1e6, 0.0], [0.0, 1e6], [-1e6, 0.0]);
        assert_eq!(pts[0], [1e6, 0.0]);
        assert_eq!(*pts.last().unwrap(), [-1e6, 0.0]);
        assert!(
            pts.iter().all(|p| p[1] >= -1e-6),
            "went the wrong way round"
        );
        assert!(pts.iter().all(|p| (p[0].hypot(p[1]) - 1e6).abs() < 1e-3));
    }

    #[test]
    fn chaining_closes_a_square_with_a_hole() {
        let sq = |s: f64, o: f64| -> Vec<Edge> {
            let c = [[o, o], [o + s, o], [o + s, o + s], [o, o + s]];
            (0..4)
                .map(|i| Edge::Open(vec![c[i], c[(i + 1) % 4]]))
                .collect()
        };
        let mut e = sq(10.0, 0.0);
        e.extend(sq(2.0, 4.0));
        let (p, broken) = build_outlines(e, 1.0);
        assert!(!broken);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].holes.len(), 1);
    }

    fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Edge {
        Edge::Closed(vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]])
    }

    #[test]
    fn a_point_on_the_lower_edge_is_inside_like_kicad() {
        let sq = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        // KiCad counts y >= p.y as above: a point on the y = 10 edge is in, on the y = 0 edge out.
        assert!(point_inside([5.0, 10.0], &sq));
        assert!(!point_inside([5.0, 0.0], &sq));
    }

    #[test]
    fn a_touching_loop_that_starts_on_the_edge_is_cut_away() {
        // Two rectangles that share part of an edge: the second starts on the first's y-max edge, so KiCad
        // takes it for a hole; the hole lies outside, so only the first rectangle is left.
        let (p, broken) = build_outlines(
            vec![rect(0.0, 0.0, 100.0, 50.0), rect(20.0, 50.0, 80.0, 90.0)],
            20.0,
        );
        assert!(!broken);
        assert_eq!(p.len(), 1);
        assert!(p[0].holes.is_empty());
        assert!(p[0].outer.iter().all(|q| q[1] <= 50));
        // Starting on the y-min edge it is an outline of its own, and the two overlap along that edge.
        let (p, _) = build_outlines(
            vec![rect(0.0, 50.0, 100.0, 100.0), rect(20.0, 50.0, 80.0, 0.0)],
            20.0,
        );
        assert_eq!(p.len(), 2);
        assert!(kicad_self_intersects(&p));
    }

    #[test]
    fn a_slot_that_shares_the_bottom_edge_notches_the_outline() {
        // KiCad counts loops that only touch as crossing, so the slot is cut from the square instead of
        // becoming a hole whose edge lies on the outline (which would fail the self-intersection check).
        let e = |a: P, b: P| Edge::Open(vec![a, b]);
        let (p, broken) = build_outlines(
            vec![
                e([0.0, 0.0], [100.0, 0.0]),
                e([100.0, 0.0], [100.0, 100.0]),
                e([100.0, 100.0], [0.0, 100.0]),
                e([0.0, 100.0], [0.0, 0.0]),
                e([40.0, 30.0], [20.0, 30.0]),
                e([20.0, 30.0], [20.0, 0.0]),
                e([20.0, 0.0], [40.0, 0.0]),
                e([40.0, 0.0], [40.0, 30.0]),
            ],
            1.0,
        );
        assert!(!broken);
        assert_eq!(p.len(), 1);
        assert!(p[0].holes.is_empty());
        assert!(p[0].outer.contains(&[20, 30]) && p[0].outer.contains(&[40, 30]));
        assert!(!kicad_self_intersects(&p));
    }

    #[test]
    fn a_gap_is_bridged_by_the_far_end_only() {
        // A square drawn as four lines, with a 5 nm gap at one corner.
        let e = |a: P, b: P| Edge::Open(vec![a, b]);
        let (p, broken) = build_outlines(
            vec![
                e([0.0, 0.0], [100.0, 0.0]),
                e([100.0, 5.0], [100.0, 100.0]),
                e([100.0, 100.0], [0.0, 100.0]),
                e([0.0, 100.0], [0.0, 0.0]),
            ],
            10.0,
        );
        assert!(!broken);
        assert_eq!(p[0].outer.len(), 4, "{:?}", p[0].outer);
        // With the gap wider than the join distance there is no loop.
        let (p, broken) = build_outlines(
            vec![
                e([0.0, 0.0], [100.0, 0.0]),
                e([100.0, 50.0], [100.0, 100.0]),
                e([100.0, 100.0], [0.0, 0.0]),
            ],
            10.0,
        );
        assert!(broken && p.is_empty());
    }

    #[test]
    fn a_lone_flat_arc_whose_ends_meet_fails_the_outline() {
        // A 3.2 µm arc on its own (Eagle "mouse bites"): KiCad keeps it as a two-point loop, whose edges then
        // fail the self-intersection check, so the board falls back to its bounding box.
        let mut e = vec![rect(0.0, 0.0, 1e6, 1e6)];
        e.push(Edge::Arc([
            [5e5, 5e5],
            [501_600.0, 500_020.0],
            [503_200.0, 5e5],
        ]));
        let (p, broken) = build_outlines(e, 10_000.0);
        assert!(!broken);
        assert!(kicad_self_intersects(&p));
    }
}
