//! The marks drawn on a capture: their geometry, hit-testing and on-screen painting.

use super::*;

/// How a text mark stands out from the screenshot behind it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum TextStyle {
    Plain,
    /// A thin outline in the contrasting color (black or white).
    Outline,
    /// A box in the contrasting color behind the text.
    Box,
}

impl TextStyle {
    const ALL: [TextStyle; 3] = [TextStyle::Plain, TextStyle::Outline, TextStyle::Box];

    /// The name stored in `state.toml`.
    pub(super) fn name(self) -> &'static str {
        match self {
            TextStyle::Plain => "Plain",
            TextStyle::Outline => "Outline",
            TextStyle::Box => "Box",
        }
    }

    pub(super) fn from_name(name: &str) -> Option<TextStyle> {
        TextStyle::ALL.into_iter().find(|t| t.name() == name)
    }
}

/// Black for light colors, white for dark ones: the text outline / box color.
pub(super) fn contrast(c: Color32) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    let luma = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
    if luma > 150.0 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

/// Outline thickness and box padding for text of `size`.
pub(super) fn outline_width(size: f32) -> f32 {
    (size / 16.0).max(1.0)
}
pub(super) fn box_padding(size: f32) -> Vec2 {
    vec2(size * 0.3, size * 0.12)
}

/// Directions of the outline copies drawn around text.
pub(super) const D: f32 = std::f32::consts::FRAC_1_SQRT_2;
pub(super) const OUTLINE_DIRS: [(f32, f32); 8] = [
    (1.0, 0.0),
    (-1.0, 0.0),
    (0.0, 1.0),
    (0.0, -1.0),
    (D, D),
    (-D, D),
    (D, -D),
    (-D, -D),
];

/// A closed ellipse outline inside `r`, as points.
pub(super) fn ellipse_points(r: Rect) -> Vec<Pos2> {
    const N: usize = 72;
    let (c, h) = (r.center(), r.size() / 2.0);
    (0..=N)
        .map(|k| {
            let a = k as f32 / N as f32 * std::f32::consts::TAU;
            c + vec2(a.cos() * h.x, a.sin() * h.y)
        })
        .collect()
}

/// Shift while drawing: `b` moved so a→b is a square's diagonal (`square`) or a
/// line at a multiple of 45°, kept inside `sel`.
/// A Marker mark: a translucent stroke or box (other marks are opaque).
pub(super) fn is_highlight(m: &Mark) -> bool {
    match m {
        Mark::Pen { color, .. } | Mark::Rect { color, .. } => color.a() < 255,
        _ => false,
    }
}

pub(super) fn constrain(a: Pos2, b: Pos2, square: bool, sel: Rect) -> Pos2 {
    let d = b - a;
    let v = if square {
        let side = d.x.abs().max(d.y.abs());
        vec2(side * d.x.signum(), side * d.y.signum())
    } else {
        let step = std::f32::consts::FRAC_PI_4;
        let angle = (d.y.atan2(d.x) / step).round() * step;
        vec2(angle.cos(), angle.sin()) * d.length()
    };
    // Shrink (keeping the shape) until the end is inside the selection.
    let mut t: f32 = 1.0;
    for (v, lo, hi, a) in [
        (v.x, sel.min.x, sel.max.x, a.x),
        (v.y, sel.min.y, sel.max.y, a.y),
    ] {
        if v > 0.0 {
            t = t.min((hi - a) / v);
        } else if v < 0.0 {
            t = t.min((lo - a) / v);
        }
    }
    a + v * t.max(0.0)
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Effect {
    Mosaic,
    Blur,
}

#[derive(Clone, PartialEq)]
pub(super) enum Mark {
    /// A rectangle, or the ellipse inside it; an outline or filled solid.
    Rect {
        a: Pos2,
        b: Pos2,
        color: Color32,
        width: f32,
        ellipse: bool,
        filled: bool,
    },
    /// A line or arrow from `a` to `b` that passes through `mid`.
    /// Dragging `mid` off-centre bends it into a smooth curve.
    Line {
        a: Pos2,
        b: Pos2,
        mid: Pos2,
        arrow: bool,
        color: Color32,
        width: f32,
    },
    Pen {
        points: Vec<Pos2>,
        color: Color32,
        width: f32,
    },
    Text {
        pos: Pos2,
        text: String,
        color: Color32,
        size: f32,
        style: TextStyle,
    },
    /// Mosaic / blur are baked into the pixels (see `rebuild_effects`).
    Effect {
        a: Pos2,
        b: Pos2,
        kind: Effect,
        strength: f32,
    },
    /// An eraser stroke: wipes out the marks drawn before it, showing the
    /// screenshot underneath (mosaic/blur included, so those stay).
    Erase { points: Vec<Pos2>, width: f32 },
    /// The eraser in Area mode: wipes everything earlier inside the rectangle.
    EraseArea { a: Pos2, b: Pos2 },
    /// A zoom bubble: a round lens at `pos` (radius `radius`) showing the
    /// screenshot around `src`, `ZOOM` times bigger, linked to a ring at `src`.
    Magnify {
        src: Pos2,
        pos: Pos2,
        radius: f32,
        color: Color32,
    },
    /// A numbered step: a filled circle of radius `size` with `n` in it.
    Step {
        pos: Pos2,
        n: u32,
        color: Color32,
        size: f32,
    },
}

/// Text size for the size setting `w` (1–12): 3 pt per step up to 28 pt,
/// then growing by the same factor per step so 12 reaches `TEXT_MAX`.
pub(super) fn text_size_for(w: f32) -> f32 {
    let knee = 10.0 + TEXT_KNEE * 3.0;
    if w <= TEXT_KNEE {
        10.0 + w * 3.0
    } else {
        knee * (TEXT_MAX / knee).powf((w - TEXT_KNEE) / (12.0 - TEXT_KNEE))
    }
}

/// The size setting for text of `size` pt (inverse of `text_size_for`).
pub(super) fn width_for_text(size: f32) -> f32 {
    let knee = 10.0 + TEXT_KNEE * 3.0;
    let w = if size <= knee {
        (size - 10.0) / 3.0
    } else {
        TEXT_KNEE + (12.0 - TEXT_KNEE) * (size / knee).ln() / (TEXT_MAX / knee).ln()
    };
    w.clamp(1.0, 12.0)
}

/// A step circle's radius for the size setting (1–12 → 10–32 pt).
pub(super) fn step_radius(width: f32) -> f32 {
    8.0 + width * 2.0
}

/// Which sides of the selection a resize grip moves.
#[derive(Clone, Copy)]
pub(super) struct Edges {
    pub(super) l: bool,
    pub(super) r: bool,
    pub(super) t: bool,
    pub(super) b: bool,
}

/// Magnified pixels stay crisp; normal 1:1 display is unaffected.
pub(super) fn effect_strength(kind: Effect, width: f32) -> f32 {
    match kind {
        Effect::Mosaic => 4.0 + width * 2.0,
        Effect::Blur => 3.0 + width * 1.5,
    }
}

// ---------- geometry helpers ----------

/// The 8 resize grips: corners and edge midpoints.
pub(super) fn grips(sel: Rect) -> [(Pos2, Edges); 8] {
    let e = |l, r, t, b| Edges { l, r, t, b };
    let c = sel.center();
    [
        (sel.left_top(), e(true, false, true, false)),
        (pos2(c.x, sel.min.y), e(false, false, true, false)),
        (sel.right_top(), e(false, true, true, false)),
        (pos2(sel.max.x, c.y), e(false, true, false, false)),
        (sel.right_bottom(), e(false, true, false, true)),
        (pos2(c.x, sel.max.y), e(false, false, false, true)),
        (sel.left_bottom(), e(true, false, false, true)),
        (pos2(sel.min.x, c.y), e(true, false, false, false)),
    ]
}

/// The rectangle of a mark that can be resized with grips.
pub(super) fn mark_box(m: &Mark) -> Option<Rect> {
    match m {
        Mark::Rect { a, b, .. } | Mark::Effect { a, b, .. } => Some(Rect::from_two_pos(*a, *b)),
        _ => None,
    }
}

/// Move the sides of `r` held by `e` to `p`. Dragging past the opposite
/// side flips which side is held.
pub(super) fn resize_rect(r: Rect, e: &mut Edges, p: Pos2) -> Rect {
    let mut r = r;
    if e.l {
        r.min.x = p.x;
    }
    if e.r {
        r.max.x = p.x;
    }
    if e.t {
        r.min.y = p.y;
    }
    if e.b {
        r.max.y = p.y;
    }
    if r.min.x > r.max.x {
        std::mem::swap(&mut e.l, &mut e.r);
    }
    if r.min.y > r.max.y {
        std::mem::swap(&mut e.t, &mut e.b);
    }
    Rect::from_two_pos(r.min, r.max)
}

pub(super) fn grip_at(sel: Rect, p: Pos2) -> Option<Edges> {
    grips(sel)
        .into_iter()
        .find(|(g, _)| (g.x - p.x).abs() <= GRIP + 4.0 && (g.y - p.y).abs() <= GRIP + 4.0)
        .map(|(_, e)| e)
}

/// The 4 corners of a text's area (text resizes from its corners only).
pub(super) fn text_corners(r: Rect) -> [Pos2; 4] {
    [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ]
}

/// Diagonal resize cursor for the corner of `r` opposite `anchor`.
pub(super) fn corner_cursor(r: Rect, anchor: Pos2) -> CursorIcon {
    let d = r.center() - anchor;
    if (d.x > 0.0) == (d.y > 0.0) {
        CursorIcon::ResizeNwSe
    } else {
        CursorIcon::ResizeNeSw
    }
}

pub(super) fn edge_cursor(e: Edges) -> CursorIcon {
    match (e.l || e.r, e.t || e.b) {
        (true, true) if (e.l && e.t) || (e.r && e.b) => CursorIcon::ResizeNwSe,
        (true, true) => CursorIcon::ResizeNeSw,
        (true, false) => CursorIcon::ResizeHorizontal,
        _ => CursorIcon::ResizeVertical,
    }
}

/// Shift `r` so it lies within `screen` (keeping its size).
pub(super) fn keep_inside(r: Rect, screen: Rect) -> Rect {
    let mut d = Vec2::ZERO;
    if r.min.x < screen.min.x {
        d.x = screen.min.x - r.min.x;
    } else if r.max.x > screen.max.x {
        d.x = screen.max.x - r.max.x;
    }
    if r.min.y < screen.min.y {
        d.y = screen.min.y - r.min.y;
    } else if r.max.y > screen.max.y {
        d.y = screen.max.y - r.max.y;
    }
    r.translate(d)
}

/// The quadratic Bézier control point that makes the curve pass through
/// `mid` at its halfway point, so the bend handle sits right on the line.
pub(super) fn control_point(a: Pos2, b: Pos2, mid: Pos2) -> Pos2 {
    pos2(
        2.0 * mid.x - 0.5 * (a.x + b.x),
        2.0 * mid.y - 0.5 * (a.y + b.y),
    )
}

/// Sample the curve a → b (through `mid`) as a polyline.
pub(super) fn curve_points(a: Pos2, b: Pos2, mid: Pos2) -> Vec<Pos2> {
    let c = control_point(a, b, mid);
    let straight = (mid - a.lerp(b, 0.5)).length() < 0.5;
    let n = if straight { 1 } else { 48 };
    (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            pos2(
                u * u * a.x + 2.0 * u * t * c.x + t * t * b.x,
                u * u * a.y + 2.0 * u * t * c.y + t * t * b.y,
            )
        })
        .collect()
}

/// Arrowhead at `b`; `a` is the direction it comes from
/// (for a curve, its control point, so the head follows the bend).
pub(super) fn arrow_head(a: Pos2, b: Pos2, width: f32) -> [Pos2; 2] {
    let d = b - a;
    if d.length() < 0.5 {
        return [b, b];
    }
    let dir = d.normalized();
    let perp = vec2(-dir.y, dir.x);
    let len = (width * 4.0).max(12.0);
    [
        b - dir * len + perp * len * 0.5,
        b - dir * len - perp * len * 0.5,
    ]
}

pub(super) fn translate_mark(m: &mut Mark, d: Vec2) {
    match m {
        Mark::Rect { a, b, .. } | Mark::Effect { a, b, .. } | Mark::EraseArea { a, b } => {
            *a += d;
            *b += d;
        }
        Mark::Line { a, b, mid, .. } => {
            *a += d;
            *b += d;
            *mid += d;
        }
        Mark::Pen { points, .. } | Mark::Erase { points, .. } => {
            points.iter_mut().for_each(|p| *p += d)
        }
        Mark::Text { pos, .. } | Mark::Step { pos, .. } => *pos += d,
        Mark::Magnify { src, pos, .. } => {
            *src += d;
            *pos += d;
        }
    }
}

/// How much a zoom bubble enlarges.
pub(super) const ZOOM: f32 = 2.0;

/// The zoom bubble's radius for the size setting `w` (1–12), and back.
pub(super) fn magnify_radius(w: f32) -> f32 {
    20.0 + w * 6.0
}
pub(super) fn magnify_width(radius: f32) -> f32 {
    (radius - 20.0) / 6.0
}

/// The line between a zoom bubble's two rings, if they don't overlap.
pub(super) fn magnify_link(src: Pos2, pos: Pos2, radius: f32) -> Option<[Pos2; 2]> {
    let d = pos - src;
    let r_src = radius / ZOOM;
    (d.length() > radius + r_src).then(|| {
        let n = d.normalized();
        [src + n * r_src, pos - n * radius]
    })
}

pub(super) fn text_rect(ctx: &egui::Context, pos: Pos2, text: &str, size: f32) -> Rect {
    let galley = ctx
        .fonts(|f| f.layout_no_wrap(text.to_owned(), FontId::proportional(size), Color32::WHITE));
    Rect::from_min_size(pos, galley.size())
}

/// The text's area including its outline or box.
pub(super) fn text_bounds(
    ctx: &egui::Context,
    pos: Pos2,
    text: &str,
    size: f32,
    style: TextStyle,
) -> Rect {
    let r = text_rect(ctx, pos, text, size);
    match style {
        TextStyle::Plain => r,
        TextStyle::Outline => r.expand(outline_width(size)),
        TextStyle::Box => r.expand2(box_padding(size)),
    }
}

pub(super) fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = if ab.length_sq() > 0.0 {
        ((p - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    p.distance(a + ab * t)
}

pub(super) fn dist_to_polyline(p: Pos2, pts: &[Pos2]) -> f32 {
    match pts {
        [] => f32::INFINITY,
        [only] => p.distance(*only),
        _ => pts
            .windows(2)
            .map(|w| dist_to_segment(p, w[0], w[1]))
            .fold(f32::INFINITY, f32::min),
    }
}

/// Is `p` on the mark? Strokes get a few points of slack so thin lines are easy to grab.
pub(super) fn mark_hit(ctx: &egui::Context, m: &Mark, p: Pos2) -> bool {
    const SLACK: f32 = 5.0;
    match m {
        Mark::Rect {
            a,
            b,
            filled: true,
            ellipse,
            ..
        } => {
            // Solid: anywhere inside counts.
            let r = Rect::from_two_pos(*a, *b).expand(SLACK);
            if *ellipse {
                let d = (p - r.center()) / (r.size() / 2.0).max(vec2(1.0, 1.0));
                d.length() <= 1.0
            } else {
                r.contains(p)
            }
        }
        Mark::Rect {
            a,
            b,
            width,
            ellipse: true,
            ..
        } => {
            // Only the outline counts, like a rectangle's border.
            dist_to_polyline(p, &ellipse_points(Rect::from_two_pos(*a, *b))) <= width / 2.0 + SLACK
        }
        Mark::Rect { a, b, width, .. } => {
            // Hollow: only the border counts, so marks inside it stay reachable.
            let r = Rect::from_two_pos(*a, *b);
            let tol = width / 2.0 + SLACK;
            r.expand(tol).contains(p) && !r.shrink(tol).contains(p)
        }
        Mark::Line {
            a, b, mid, width, ..
        } => dist_to_polyline(p, &curve_points(*a, *b, *mid)) <= width / 2.0 + SLACK,
        Mark::Pen { points, width, .. } => dist_to_polyline(p, points) <= width / 2.0 + SLACK,
        Mark::Text {
            pos,
            text,
            size,
            style,
            ..
        } => text_bounds(ctx, *pos, text, *size, *style)
            .expand(3.0)
            .contains(p),
        Mark::Effect { a, b, .. } => Rect::from_two_pos(*a, *b).contains(p),
        Mark::Step { pos, size, .. } => pos.distance(p) <= size + SLACK,
        Mark::Magnify {
            src, pos, radius, ..
        } => pos.distance(p) <= *radius + SLACK || src.distance(p) <= radius / ZOOM + SLACK,
        Mark::Erase { .. } | Mark::EraseArea { .. } => false, // invisible: can't be grabbed
    }
}

/// An eraser stroke as a textured mesh: the screenshot itself, drawn in the
/// shape of a round brush following `points` (radius `r`).
pub(super) fn erase_mesh(points: &[Pos2], r: f32, (tex, full): Underlay) -> egui::Mesh {
    let mut mesh = egui::Mesh::with_texture(tex);
    let uv = |p: Pos2| {
        pos2(
            (p.x - full.min.x) / full.width(),
            (p.y - full.min.y) / full.height(),
        )
    };
    let mut fan = |pts: &[Pos2]| {
        let base = mesh.vertices.len() as u32;
        for &p in pts {
            mesh.vertices.push(egui::epaint::Vertex {
                pos: p,
                uv: uv(p),
                color: Color32::WHITE,
            });
        }
        for i in 1..pts.len() as u32 - 1 {
            mesh.add_triangle(base, base + i, base + i + 1);
        }
    };
    const SIDES: usize = 20;
    for &c in points {
        let dab: Vec<Pos2> = (0..SIDES)
            .map(|k| {
                let a = k as f32 / SIDES as f32 * std::f32::consts::TAU;
                c + vec2(a.cos(), a.sin()) * r
            })
            .collect();
        fan(&dab);
    }
    for seg in points.windows(2) {
        let d = seg[1] - seg[0];
        if d.length() > 1e-3 {
            let n = vec2(-d.y, d.x).normalized() * r;
            fan(&[seg[0] + n, seg[1] + n, seg[1] - n, seg[0] - n]);
        }
    }
    mesh
}

/// Bounding box of a mark, for the selection outline.
pub(super) fn mark_bounds(ctx: &egui::Context, m: &Mark) -> Rect {
    let around = |pts: &[Pos2], width: f32| {
        let mut r = Rect::NOTHING;
        pts.iter().for_each(|p| r.extend_with(*p));
        r.expand(width / 2.0)
    };
    match m {
        Mark::Rect { a, b, width, .. } => Rect::from_two_pos(*a, *b).expand(width / 2.0),
        Mark::Line {
            a, b, mid, width, ..
        } => around(&curve_points(*a, *b, *mid), *width),
        Mark::Pen { points, width, .. } => around(points, *width),
        Mark::Text {
            pos,
            text,
            size,
            style,
            ..
        } => text_bounds(ctx, *pos, text, *size, *style),
        Mark::Effect { a, b, .. } => Rect::from_two_pos(*a, *b),
        Mark::Erase { points, width } => around(points, *width),
        Mark::EraseArea { a, b } => Rect::from_two_pos(*a, *b),
        Mark::Step { pos, size, .. } => Rect::from_center_size(*pos, Vec2::splat(size * 2.0)),
        Mark::Magnify {
            src, pos, radius, ..
        } => Rect::from_center_size(*pos, Vec2::splat(radius * 2.0))
            .union(Rect::from_center_size(
                *src,
                Vec2::splat(radius / ZOOM * 2.0),
            ))
            .expand(1.5),
    }
}

/// A step circle's white ring and its number's font size, for radius `size`.
pub(super) fn step_ring(size: f32) -> f32 {
    (size * 0.12).max(1.5)
}
pub(super) fn step_font(size: f32) -> f32 {
    size * 1.15
}

pub(super) fn is_erase(m: Option<&Mark>) -> bool {
    matches!(m, Some(Mark::Erase { .. } | Mark::EraseArea { .. }))
}

/// The screenshot's texture and where it's drawn, so the eraser can paint it back.
pub(super) type Underlay = (egui::TextureId, Rect);

pub(super) fn paint_mark(p: &Painter, mark: &Mark, under: Underlay) {
    match mark {
        Mark::Step {
            pos,
            n,
            color,
            size,
        } => {
            p.circle(
                *pos,
                *size,
                *color,
                Stroke::new(step_ring(*size), Color32::WHITE),
            );
            let font = FontId::proportional(step_font(*size));
            p.text(
                *pos,
                Align2::CENTER_CENTER,
                n.to_string(),
                font,
                contrast(*color),
            );
        }
        Mark::Erase { points, width } => {
            p.add(erase_mesh(points, width / 2.0, under));
        }
        Mark::Magnify {
            src,
            pos,
            radius,
            color,
        } => {
            let (tex, full) = under;
            let uv = |q: Pos2| {
                pos2(
                    (q.x - full.min.x) / full.width(),
                    (q.y - full.min.y) / full.height(),
                )
            };
            let thin = Stroke::new(2.0_f32, *color);
            if let Some(link) = magnify_link(*src, *pos, *radius) {
                p.line_segment(link, thin);
            }
            p.circle_stroke(*src, radius / ZOOM, thin);
            // The lens: the screenshot around `src`, drawn bigger in a circle.
            let mut mesh = egui::Mesh::with_texture(tex);
            mesh.vertices.push(egui::epaint::Vertex {
                pos: *pos,
                uv: uv(*src),
                color: Color32::WHITE,
            });
            const SIDES: u32 = 64;
            for k in 0..=SIDES {
                let a = k as f32 / SIDES as f32 * std::f32::consts::TAU;
                let dir = vec2(a.cos(), a.sin());
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: *pos + dir * *radius,
                    uv: uv(*src + dir * (radius / ZOOM)),
                    color: Color32::WHITE,
                });
                if k > 0 {
                    mesh.add_triangle(0, k, k + 1);
                }
            }
            p.add(mesh);
            p.circle_stroke(*pos, *radius, Stroke::new(3.0_f32, *color));
        }
        Mark::EraseArea { a, b } => {
            let (tex, full) = under;
            let r = Rect::from_two_pos(*a, *b);
            let uv = |q: Pos2| {
                pos2(
                    (q.x - full.min.x) / full.width(),
                    (q.y - full.min.y) / full.height(),
                )
            };
            p.image(
                tex,
                r,
                Rect::from_min_max(uv(r.min), uv(r.max)),
                Color32::WHITE,
            );
        }
        Mark::Rect {
            a,
            b,
            color,
            filled: true,
            ellipse,
            ..
        } => {
            let r = Rect::from_two_pos(*a, *b);
            if *ellipse {
                p.add(egui::Shape::convex_polygon(
                    ellipse_points(r),
                    *color,
                    Stroke::NONE,
                ));
            } else {
                p.rect_filled(r, 0.0, *color);
            }
        }
        Mark::Rect {
            a,
            b,
            color,
            width,
            ellipse,
            ..
        } => {
            let r = Rect::from_two_pos(*a, *b);
            if *ellipse {
                p.add(egui::Shape::line(
                    ellipse_points(r),
                    Stroke::new(*width, *color),
                ));
            } else {
                p.rect_stroke(r, 0.0, Stroke::new(*width, *color));
            }
        }
        Mark::Line {
            a,
            b,
            mid,
            arrow,
            color,
            width,
        } => {
            let st = Stroke::new(*width, *color);
            p.add(egui::Shape::line(curve_points(*a, *b, *mid), st));
            if *arrow {
                for h in arrow_head(control_point(*a, *b, *mid), *b, *width) {
                    p.line_segment([h, *b], st);
                }
            }
        }
        Mark::Pen {
            points,
            color,
            width,
        } => {
            p.add(egui::Shape::line(
                points.clone(),
                Stroke::new(*width, *color),
            ));
        }
        Mark::Text {
            pos,
            text,
            color,
            size,
            style,
        } => {
            let font = FontId::proportional(*size);
            let back = contrast(*color);
            match style {
                TextStyle::Plain => {}
                TextStyle::Outline => {
                    let o = outline_width(*size);
                    for (dx, dy) in OUTLINE_DIRS {
                        p.text(
                            *pos + vec2(dx, dy) * o,
                            Align2::LEFT_TOP,
                            text,
                            font.clone(),
                            back,
                        );
                    }
                }
                TextStyle::Box => {
                    let r = text_rect(p.ctx(), *pos, text, *size).expand2(box_padding(*size));
                    p.rect_filled(r, 0.0, back);
                }
            }
            p.text(*pos, Align2::LEFT_TOP, text, font, *color);
        }
        Mark::Effect { a, b, .. } => {
            // Only shown while dragging; the real effect is in the pixels.
            let r = Rect::from_two_pos(*a, *b);
            let pts = [
                r.left_top(),
                r.right_top(),
                r.right_bottom(),
                r.left_bottom(),
                r.left_top(),
            ];
            p.extend(egui::Shape::dashed_line(
                &pts,
                Stroke::new(1.5_f32, Color32::WHITE),
                6.0,
                4.0,
            ));
        }
    }
}
