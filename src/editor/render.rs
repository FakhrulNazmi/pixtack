//! Burning the marks into pixels: the exported image, and mosaic / blur.

use super::*;

pub(super) fn tex_options() -> TextureOptions {
    TextureOptions {
        magnification: egui::TextureFilter::Nearest,
        minification: egui::TextureFilter::Linear,
        ..Default::default()
    }
}

/// Pixel bounds (x0, y0, x1, y1) covering both, either may be missing.
pub(super) fn union_px(
    a: Option<(u32, u32, u32, u32)>,
    b: Option<(u32, u32, u32, u32)>,
) -> Option<(u32, u32, u32, u32)> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
        (a, b) => a.or(b),
    }
}

/// Pixel bounds of an eraser stroke (a little generous), clamped to the image.
pub(super) fn stroke_bounds(pts: &[[f32; 2]], width: f32, w: u32, h: u32) -> (u32, u32, u32, u32) {
    let r = (width / 2.0).max(0.5) + 1.0;
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in pts {
        (x0, y0, x1, y1) = (x0.min(p[0]), y0.min(p[1]), x1.max(p[0]), y1.max(p[1]));
    }
    if pts.is_empty() {
        return (0, 0, 0, 0);
    }
    let clamp = |v: f32, lim: u32| (v.max(0.0) as u32).min(lim);
    (
        clamp((x0 - r).floor(), w),
        clamp((y0 - r).floor(), h),
        clamp((x1 + r).ceil() + 1.0, w),
        clamp((y1 + r).ceil() + 1.0, h),
    )
}

/// The pixels in [x0, x1) × [y0, y1) as an image, for a partial texture upload.
pub(super) fn region(shot: &Shot, x0: u32, y0: u32, x1: u32, y1: u32) -> egui::ColorImage {
    let (w, row) = (shot.width as usize, (x1 - x0) as usize * 4);
    let mut rgba = Vec::with_capacity(row * (y1 - y0) as usize);
    for y in y0 as usize..y1 as usize {
        let from = (y * w + x0 as usize) * 4;
        rgba.extend_from_slice(&shot.rgba[from..from + row]);
    }
    egui::ColorImage::from_rgba_unmultiplied([(x1 - x0) as usize, (y1 - y0) as usize], &rgba)
}

impl Editor {
    // ---------- coordinates & effects ----------

    /// A rect in egui points → clamped pixel bounds (x0, y0, x1, y1) on the full capture.
    pub(super) fn px_rect(&self, r: Rect) -> (u32, u32, u32, u32) {
        let (s, o) = (self.scale, self.origin);
        let px = |v: f32, lim: u32| (v.round().max(0.0) as u32).min(lim);
        let (w, h) = (self.shot().width, self.shot().height);
        (
            px((r.min.x - o.x) * s, w),
            px((r.min.y - o.y) * s, h),
            px((r.max.x - o.x) * s, w),
            px((r.max.y - o.y) * s, h),
        )
    }

    /// What the editor shows: the capture with mosaic/blur applied.
    pub(super) fn shot(&self) -> &Shot {
        self.effected.as_ref().unwrap_or(&self.original)
    }

    /// Re-apply every mosaic/blur and upload the pixels that changed.
    pub(super) fn rebuild_effects(&mut self, ctx: &egui::Context) {
        // In drawing order, so an eraser stroke wipes the mosaic/blur drawn
        // before it (back to the original pixels) but not the ones after it.
        enum Job {
            Effect((u32, u32, u32, u32), Effect, f32),
            Brush(Vec<[f32; 2]>, f32),
            Area((u32, u32, u32, u32)),
        }
        let (o, s) = (self.origin, self.scale);
        let to_px = |p: &Pos2| [(p.x - o.x) * s, (p.y - o.y) * s];
        let jobs: Vec<Job> = self
            .marks
            .iter()
            .chain(self.current.as_ref().filter(|m| is_erase(Some(*m))))
            .filter_map(|m| match m {
                Mark::Effect {
                    a,
                    b,
                    kind,
                    strength,
                } => Some(Job::Effect(
                    self.px_rect(Rect::from_two_pos(*a, *b)),
                    *kind,
                    *strength,
                )),
                Mark::Erase { points, width } => {
                    Some(Job::Brush(points.iter().map(to_px).collect(), width * s))
                }
                Mark::EraseArea { a, b } => {
                    Some(Job::Area(self.px_rect(Rect::from_two_pos(*a, *b))))
                }
                _ => None,
            })
            .collect();

        // Only pixels the jobs touch now, or touched last time, can change.
        let (w, h) = (self.original.width, self.original.height);
        let mut now = None;
        let mut any_effect = false;
        for job in &jobs {
            let r = match job {
                Job::Effect(r, ..) => {
                    any_effect = true;
                    *r
                }
                Job::Area(r) => *r,
                Job::Brush(pts, bw) => stroke_bounds(pts, *bw, w, h),
            };
            now = union_px(now, Some(r));
        }
        let dirty = union_px(now, self.effects_px.take());
        self.effects_px = if any_effect { now } else { None };

        if !any_effect {
            self.effected = None; // no second copy while it would equal the original
        } else {
            let original = &self.original;
            let shot = self.effected.get_or_insert_with(|| original.clone());
            if let Some((x0, y0, x1, y1)) = dirty {
                raster::restore_rect(shot, original, x0, y0, x1, y1);
            }
            let mut applied = false;
            for job in jobs {
                match job {
                    Job::Effect((x0, y0, x1, y1), kind, strength) => {
                        applied = true;
                        let amount = (strength * s).round().max(1.0);
                        match kind {
                            Effect::Mosaic => raster::pixelate(shot, x0, y0, x1, y1, amount as u32),
                            Effect::Blur => raster::blur(shot, x0, y0, x1, y1, amount as usize),
                        }
                    }
                    // Nothing to wipe until some mosaic/blur exists.
                    Job::Brush(pts, bw) if applied => {
                        raster::restore_polyline(shot, original, &pts, bw)
                    }
                    Job::Area((x0, y0, x1, y1)) if applied => {
                        raster::restore_rect(shot, original, x0, y0, x1, y1)
                    }
                    _ => {}
                }
            }
        }

        let shot = self.effected.as_ref().unwrap_or(&self.original);
        match (self.texture.as_mut(), dirty) {
            (None, _) => {
                let img = egui::ColorImage::from_rgba_unmultiplied(
                    [shot.width as usize, shot.height as usize],
                    &shot.rgba,
                );
                self.texture = Some(ctx.load_texture("screenshot", img, tex_options()));
            }
            (Some(t), Some((x0, y0, x1, y1))) if x1 > x0 && y1 > y0 => t.set_partial(
                [x0 as usize, y0 as usize],
                region(shot, x0, y0, x1, y1),
                tex_options(),
            ),
            _ => {}
        }
        self.effects_dirty = false;
    }

    /// Crop the selection and burn the annotations into real pixels.
    pub(super) fn render(&self) -> Shot {
        let sel = self.selection.expect("render needs a selection");
        let (s, o) = (self.scale, self.origin);
        let (x0, y0, x1, y1) = self.px_rect(sel);
        let (w, h) = ((x1 - x0).max(1), (y1 - y0).max(1));
        let (x0, y0) = (
            x0.min(self.shot().width - w),
            y0.min(self.shot().height - h),
        );

        let mut rgba = vec![0u8; (w * h * 4) as usize];
        let row = (w * 4) as usize;
        for y in 0..h as usize {
            let src = ((y0 as usize + y) * self.shot().width as usize + x0 as usize) * 4;
            rgba[y * row..(y + 1) * row].copy_from_slice(&self.shot().rgba[src..src + row]);
        }
        let mut out = Shot {
            width: w,
            height: h,
            rgba,
        };

        // Same font egui shows on screen, so exported text matches.
        let fonts = egui::FontDefinitions::default();
        let font_bytes: Option<&[u8]> = fonts
            .families
            .get(&egui::FontFamily::Proportional)
            .and_then(|names| names.first())
            .and_then(|name| fonts.font_data.get(name))
            .map(|data| &data.font[..]);
        let font = font_bytes.and_then(|b| ab_glyph::FontRef::try_from_slice(b).ok());

        let to_px = |p: Pos2| [(p.x - o.x) * s - x0 as f32, (p.y - o.y) * s - y0 as f32];
        // What the eraser brings back: the screenshot with mosaic/blur, no marks.
        let base = self
            .marks
            .iter()
            .any(|m| is_erase(Some(m)))
            .then(|| out.clone());
        for mark in &self.marks {
            match mark {
                Mark::Rect {
                    a,
                    b,
                    color,
                    filled: true,
                    ellipse,
                    ..
                } => {
                    let r = Rect::from_two_pos(*a, *b);
                    let ([x0, y0], [x1, y1]) = (to_px(r.min), to_px(r.max));
                    let c = color.to_srgba_unmultiplied();
                    if *ellipse {
                        raster::fill_ellipse(&mut out, x0, y0, x1, y1, c);
                    } else {
                        let px = |v: f32| v.round().max(0.0) as u32;
                        raster::fill_rect(&mut out, px(x0), px(y0), px(x1), px(y1), c);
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
                    let pts: Vec<[f32; 2]> = if *ellipse {
                        ellipse_points(r).into_iter().map(to_px).collect()
                    } else {
                        [
                            r.left_top(),
                            r.right_top(),
                            r.right_bottom(),
                            r.left_bottom(),
                            r.left_top(),
                        ]
                        .map(to_px)
                        .to_vec()
                    };
                    raster::stroke_polyline(
                        &mut out,
                        &pts,
                        width * s,
                        color.to_srgba_unmultiplied(),
                    );
                }
                Mark::Line {
                    a,
                    b,
                    mid,
                    arrow,
                    color,
                    width,
                } => {
                    let c = color.to_srgba_unmultiplied();
                    let pts: Vec<[f32; 2]> =
                        curve_points(*a, *b, *mid).into_iter().map(to_px).collect();
                    raster::stroke_polyline(&mut out, &pts, width * s, c);
                    if *arrow {
                        let [h1, h2] = arrow_head(control_point(*a, *b, *mid), *b, *width);
                        raster::stroke_polyline(
                            &mut out,
                            &[to_px(h1), to_px(*b), to_px(h2)],
                            width * s,
                            c,
                        );
                    }
                }
                Mark::Pen {
                    points,
                    color,
                    width,
                } => {
                    let pts: Vec<[f32; 2]> = points.iter().copied().map(to_px).collect();
                    raster::stroke_polyline(
                        &mut out,
                        &pts,
                        width * s,
                        color.to_srgba_unmultiplied(),
                    );
                }
                Mark::Text {
                    pos,
                    text,
                    color,
                    size,
                    style,
                } => {
                    if let Some(font) = &font {
                        let [x, y] = to_px(*pos);
                        let px = size * s;
                        let back = contrast(*color).to_srgba_unmultiplied();
                        match style {
                            TextStyle::Plain => {}
                            TextStyle::Outline => {
                                let o = outline_width(*size) * s;
                                for (dx, dy) in OUTLINE_DIRS {
                                    raster::draw_text(
                                        &mut out,
                                        font,
                                        text,
                                        x + dx * o,
                                        y + dy * o,
                                        px,
                                        back,
                                    );
                                }
                            }
                            TextStyle::Box => {
                                let (w, h) = raster::text_size(font, text, px);
                                let pad = box_padding(*size) * s;
                                let r = |v: f32| v.round().max(0.0) as u32;
                                raster::fill_rect(
                                    &mut out,
                                    r(x - pad.x),
                                    r(y - pad.y),
                                    r(x + w + pad.x),
                                    r(y + h + pad.y),
                                    back,
                                );
                            }
                        }
                        raster::draw_text(
                            &mut out,
                            font,
                            text,
                            x,
                            y,
                            px,
                            color.to_srgba_unmultiplied(),
                        );
                    }
                }
                Mark::Step {
                    pos,
                    n,
                    color,
                    size,
                } => {
                    let [x, y] = to_px(*pos);
                    let r = size * s;
                    raster::fill_ellipse(
                        &mut out,
                        x - r,
                        y - r,
                        x + r,
                        y + r,
                        color.to_srgba_unmultiplied(),
                    );
                    let ring = Rect::from_center_size(*pos, Vec2::splat(size * 2.0));
                    let pts: Vec<[f32; 2]> = ellipse_points(ring).into_iter().map(to_px).collect();
                    raster::stroke_polyline(&mut out, &pts, step_ring(*size) * s, [255; 4]);
                    if let Some(font) = &font {
                        let (text, px) = (n.to_string(), step_font(*size) * s);
                        let (w, h) = raster::text_size(font, &text, px);
                        let c = contrast(*color).to_srgba_unmultiplied();
                        raster::draw_text(&mut out, font, &text, x - w / 2.0, y - h / 2.0, px, c);
                    }
                }
                Mark::Magnify {
                    src,
                    pos,
                    radius,
                    color,
                } => {
                    let c = color.to_srgba_unmultiplied();
                    // The screenshot (with mosaic/blur, without marks), in its own pixels.
                    let [sx, sy] = to_px(*src);
                    let from = [sx + x0 as f32, sy + y0 as f32];
                    raster::magnify(&mut out, self.shot(), to_px(*pos), radius * s, from, ZOOM);
                    let ring = |at: Pos2, r: f32| -> Vec<[f32; 2]> {
                        let mut pts: Vec<[f32; 2]> =
                            ellipse_points(Rect::from_center_size(at, Vec2::splat(r * 2.0)))
                                .into_iter()
                                .map(to_px)
                                .collect();
                        if let Some(first) = pts.first().copied() {
                            pts.push(first);
                        }
                        pts
                    };
                    if let Some([a, b]) = magnify_link(*src, *pos, *radius) {
                        raster::stroke_polyline(&mut out, &[to_px(a), to_px(b)], 2.0 * s, c);
                    }
                    raster::stroke_polyline(&mut out, &ring(*src, radius / ZOOM), 2.0 * s, c);
                    raster::stroke_polyline(&mut out, &ring(*pos, *radius), 3.0 * s, c);
                }
                Mark::Effect { .. } => {} // already baked into self.shot
                Mark::Erase { points, width } => {
                    let pts: Vec<[f32; 2]> = points.iter().copied().map(to_px).collect();
                    if let Some(base) = &base {
                        raster::restore_polyline(&mut out, base, &pts, width * s);
                    }
                }
                Mark::EraseArea { a, b } => {
                    let (p, q) = (to_px(*a), to_px(*b));
                    let px = |v: f32| v.round().max(0.0) as u32;
                    if let Some(base) = &base {
                        raster::restore_rect(
                            &mut out,
                            base,
                            px(p[0].min(q[0])),
                            px(p[1].min(q[1])),
                            px(p[0].max(q[0])),
                            px(p[1].max(q[1])),
                        );
                    }
                }
            }
        }
        out
    }
}
