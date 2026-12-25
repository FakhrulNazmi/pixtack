//! The toolbar: hand-drawn icons, buttons and the colour palette.

use super::*;

pub(super) const ICON_BTN: f32 = 32.0;

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Move,
    Rect,
    Ellipse,
    Outline,
    Filled,
    Line,
    Arrow,
    Pen,
    Marker,
    MarkerFree,
    MarkerArea,
    Eraser,
    EraseBrush,
    EraseArea,
    Text,
    TextPlain,
    TextOutline,
    TextBox,
    Mosaic,
    Blur,
    Step,
    Undo,
    Redo,
    Scroll,
    Pin,
    Save,
    Cancel,
    Copy,
    Ocr,
    Qr,
    Magnify,
}

/// A square button with a hand-drawn icon (no icon font needed).
pub(super) fn icon_button(ui: &mut egui::Ui, icon: Icon, tip: &str) -> egui::Response {
    icon_toggle(ui, icon, tip, false)
}

/// The palette's preset colours, two rows of five.
pub(super) const PRESET_COLORS: [(&str, [u8; 3]); 10] = [
    ("Red", [255, 40, 40]),
    ("Orange", [255, 140, 26]),
    ("Yellow", [255, 214, 10]),
    ("Green", [46, 184, 75]),
    ("Blue", [30, 111, 255]),
    ("Purple", [142, 68, 236]),
    ("Pink", [255, 79, 163]),
    ("Black", [0, 0, 0]),
    ("Grey", [138, 138, 138]),
    ("White", [255, 255, 255]),
];
/// How many custom colours the palette remembers.
pub(super) const RECENT_COLORS: usize = 3;

/// The toolbar's colour button: the current colour and a small arrow.
pub(super) fn color_button(
    ui: &mut egui::Ui,
    color: Color32,
    open: bool,
    tip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(44.0, ICON_BTN - 8.0), egui::Sense::click());
    let resp = resp.on_hover_text(tip);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if resp.hovered() || open {
            p.rect_filled(rect.expand(2.0), 6.0, ui.visuals().widgets.hovered.bg_fill);
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let sw = Rect::from_min_size(rect.min + vec2(2.0, 2.0), vec2(26.0, rect.height() - 4.0));
        p.rect_filled(sw, 4.0, color);
        p.rect_stroke(sw, 4.0, Stroke::new(1.0_f32, Color32::from_gray(140)));
        let c = pos2(rect.max.x - 8.0, rect.center().y);
        let tri = if open {
            vec![c + vec2(-4.0, 2.0), c + vec2(4.0, 2.0), c + vec2(0.0, -3.0)]
        } else {
            vec![
                c + vec2(-4.0, -2.0),
                c + vec2(4.0, -2.0),
                c + vec2(0.0, 3.0),
            ]
        };
        let fg = if open {
            ACCENT
        } else {
            ui.visuals().strong_text_color()
        };
        p.add(egui::Shape::convex_polygon(tri, fg, Stroke::NONE));
    }
    resp
}

/// One colour in the palette; the current one has a ring.
pub(super) fn swatch(
    ui: &mut egui::Ui,
    color: Color32,
    current: bool,
    tip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::click());
    let resp = resp.on_hover_text(tip);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let inner = if resp.hovered() {
            rect
        } else {
            rect.shrink(1.0)
        };
        p.rect_filled(inner, 5.0, color);
        p.rect_stroke(inner, 5.0, Stroke::new(1.0_f32, Color32::from_gray(110)));
        if current {
            p.rect_stroke(rect.expand(2.5), 7.0, Stroke::new(2.0_f32, ACCENT));
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
    }
    resp
}

/// Like `icon_button`, highlighted while `selected` (the active tool).
pub(super) fn icon_toggle(
    ui: &mut egui::Ui,
    icon: Icon,
    tip: &str,
    selected: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ICON_BTN, ICON_BTN), egui::Sense::click());
    let resp = resp.on_hover_text(tip);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if selected {
            p.rect_filled(rect, 6.0, Color32::from_rgba_unmultiplied(0, 174, 255, 45));
        }
        if resp.hovered() {
            let bg = if resp.is_pointer_button_down_on() {
                ui.visuals().widgets.active.bg_fill
            } else {
                ui.visuals().widgets.hovered.bg_fill
            };
            p.rect_filled(rect, 6.0, bg);
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let color = match icon {
            _ if selected => ACCENT,
            Icon::Cancel => Color32::from_rgb(235, 87, 87),
            Icon::Copy => ACCENT,
            _ => ui.visuals().strong_text_color(),
        };
        draw_icon(p, rect.center(), icon, Stroke::new(1.8_f32, color));
    }
    resp
}

/// Icons are drawn on a 20x20 grid centred on `c`.
pub(super) fn draw_icon(p: &Painter, c: Pos2, icon: Icon, s: Stroke) {
    let pt = |x: f32, y: f32| c + vec2(x, y);
    let line = |pts: Vec<Pos2>| {
        p.add(egui::Shape::line(pts, s));
    };
    match icon {
        Icon::Move => {
            // Four-way arrow.
            line(vec![pt(-8.0, 0.0), pt(8.0, 0.0)]);
            line(vec![pt(0.0, -8.0), pt(0.0, 8.0)]);
            line(vec![pt(-5.0, -3.0), pt(-8.0, 0.0), pt(-5.0, 3.0)]);
            line(vec![pt(5.0, -3.0), pt(8.0, 0.0), pt(5.0, 3.0)]);
            line(vec![pt(-3.0, -5.0), pt(0.0, -8.0), pt(3.0, -5.0)]);
            line(vec![pt(-3.0, 5.0), pt(0.0, 8.0), pt(3.0, 5.0)]);
        }
        Icon::Rect => {
            p.rect_stroke(Rect::from_center_size(c, vec2(16.0, 12.0)), 1.5, s);
        }
        Icon::Ellipse => {
            p.add(egui::Shape::closed_line(
                ellipse_points(Rect::from_center_size(c, vec2(17.0, 13.0))),
                s,
            ));
        }
        Icon::Outline => {
            p.rect_stroke(Rect::from_center_size(c, vec2(14.0, 14.0)), 2.0, s);
        }
        Icon::Filled => {
            p.rect_filled(Rect::from_center_size(c, vec2(14.0, 14.0)), 2.0, s.color);
        }
        Icon::Line => line(vec![pt(-7.0, 7.0), pt(7.0, -7.0)]),
        Icon::Arrow => {
            line(vec![pt(-7.0, 7.0), pt(7.0, -7.0)]);
            line(vec![pt(0.0, -7.0), pt(7.0, -7.0), pt(7.0, 0.0)]);
        }
        Icon::Pen => {
            // A pencil, tip at the bottom left: body, sharpened end, lead.
            let (dir, n) = (vec2(1.0, -1.0) / 2f32.sqrt(), vec2(1.0, 1.0) / 2f32.sqrt());
            let tip = pt(-8.0, 8.0);
            let at = |along: f32, side: f32| tip + dir * along + n * side;
            let half = 3.0;
            // Body with a flat end, and the cone down to the tip.
            p.add(egui::Shape::closed_line(
                vec![
                    at(0.0, 0.0),
                    at(6.0, -half),
                    at(20.0, -half),
                    at(20.0, half),
                    at(6.0, half),
                ],
                s,
            ));
            p.line_segment([at(6.0, -half), at(6.0, half)], s); // where the wood starts
            p.line_segment([at(17.0, -half), at(17.0, half)], s); // the eraser band
            p.circle_filled(at(1.2, 0.0), 1.2, s.color); // the lead
        }
        Icon::Marker => {
            // A highlighter pen, tilted like the pencil, over the see-through
            // stripe it just drew.
            let [r, g, b, _] = s.color.to_array();
            let stripe = Stroke::new(5.0_f32, Color32::from_rgba_unmultiplied(r, g, b, 110));
            p.line_segment([pt(-9.0, 8.0), pt(1.0, 8.0)], stripe);
            let (dir, n) = (vec2(1.0, -1.0) / 2f32.sqrt(), vec2(1.0, 1.0) / 2f32.sqrt());
            let tip = pt(-5.0, 6.0);
            let at = |along: f32, side: f32| tip + dir * along + n * side;
            let half = 3.5;
            // Chisel tip (cut at a slant), a wider body, and the cap band.
            p.add(egui::Shape::closed_line(
                vec![
                    at(0.0, -1.5),
                    at(1.5, 1.5),
                    at(5.0, half),
                    at(17.0, half),
                    at(17.0, -half),
                    at(5.0, -half),
                ],
                s,
            ));
            p.line_segment([at(5.0, -half), at(5.0, half)], s);
            p.line_segment([at(13.0, -half), at(13.0, half)], s);
        }
        Icon::MarkerFree => {
            // A wide, translucent wave: follows the mouse.
            let [r, g, b, _] = s.color.to_array();
            let wide = Stroke::new(5.0_f32, Color32::from_rgba_unmultiplied(r, g, b, 110));
            let wave: Vec<Pos2> = (0..=12)
                .map(|i| {
                    let x = -6.0 + i as f32;
                    pt(x, 3.0 * (x * 0.55).sin())
                })
                .collect();
            p.add(egui::Shape::line(wave, wide));
        }
        Icon::MarkerArea => {
            // A translucent box with a few "text" lines through it.
            let [r, g, b, _] = s.color.to_array();
            let r_ = Rect::from_center_size(c, vec2(16.0, 10.0));
            p.rect_filled(r_, 1.5, Color32::from_rgba_unmultiplied(r, g, b, 90));
            let thin = Stroke::new(1.2_f32, s.color);
            p.line_segment([pt(-6.0, -2.0), pt(6.0, -2.0)], thin);
            p.line_segment([pt(-6.0, 2.0), pt(3.0, 2.0)], thin);
        }
        Icon::Text => {
            p.text(
                c,
                Align2::CENTER_CENTER,
                "A",
                FontId::proportional(19.0),
                s.color,
            );
        }
        Icon::Step => {
            p.circle_filled(c, 9.0, s.color);
            p.text(
                c,
                Align2::CENTER_CENTER,
                "1",
                FontId::proportional(13.0),
                contrast(s.color),
            );
        }
        Icon::TextPlain => {
            p.text(
                c,
                Align2::CENTER_CENTER,
                "A",
                FontId::proportional(18.0),
                s.color,
            );
        }
        Icon::TextOutline => {
            let f = FontId::proportional(18.0);
            for (dx, dy) in OUTLINE_DIRS {
                p.text(
                    c + vec2(dx, dy) * 1.3,
                    Align2::CENTER_CENTER,
                    "A",
                    f.clone(),
                    s.color,
                );
            }
            p.text(c, Align2::CENTER_CENTER, "A", f, Color32::WHITE);
        }
        Icon::TextBox => {
            p.rect_filled(Rect::from_center_size(c, vec2(18.0, 18.0)), 3.0, s.color);
            p.text(
                c,
                Align2::CENTER_CENTER,
                "A",
                FontId::proportional(15.0),
                Color32::WHITE,
            );
        }
        Icon::EraseBrush => {
            // A dot: the round brush.
            p.circle_filled(c, 4.0, s.color);
        }
        Icon::EraseArea => {
            p.rect_stroke(Rect::from_center_size(c, vec2(16.0, 12.0)), 1.5, s);
        }
        Icon::Eraser => {
            // A block eraser tilted 45°, its rubber end filled, resting on a line.
            let (u, v) = (
                vec2(1.0, -1.0) * std::f32::consts::FRAC_1_SQRT_2,
                vec2(1.0, 1.0) * std::f32::consts::FRAC_1_SQRT_2,
            );
            let mid = pt(0.0, -1.0);
            let corner = |a: f32, b: f32| mid + u * a + v * b;
            let body = vec![
                corner(8.0, 4.0),
                corner(8.0, -4.0),
                corner(-8.0, -4.0),
                corner(-8.0, 4.0),
            ];
            p.add(egui::Shape::convex_polygon(
                vec![
                    corner(-1.0, 4.0),
                    corner(-1.0, -4.0),
                    corner(-8.0, -4.0),
                    corner(-8.0, 4.0),
                ],
                s.color,
                Stroke::NONE,
            ));
            p.add(egui::Shape::closed_line(body, s));
            line(vec![pt(-2.0, 8.5), pt(8.5, 8.5)]);
        }
        Icon::Mosaic => {
            // 3x3 checker of solid and faded squares.
            let [r, g, b, _] = s.color.to_array();
            for row in 0..3 {
                for col in 0..3 {
                    let alpha = if (row + col) % 2 == 0 { 255 } else { 80 };
                    let min = pt(-7.5 + col as f32 * 5.0, -7.5 + row as f32 * 5.0);
                    p.rect_filled(
                        Rect::from_min_size(min, vec2(5.0, 5.0)),
                        0.0,
                        Color32::from_rgba_unmultiplied(r, g, b, alpha),
                    );
                }
            }
        }
        Icon::Blur => {
            // Soft dot: rings fading outwards.
            let [r, g, b, _] = s.color.to_array();
            for (radius, alpha) in [(8.5, 45), (6.0, 100), (3.5, 255)] {
                p.circle_filled(c, radius, Color32::from_rgba_unmultiplied(r, g, b, alpha));
            }
        }
        Icon::Undo | Icon::Redo => {
            // A curved arrow: arc over the top, arrowhead on the left (undo) or right (redo).
            let dir = if matches!(icon, Icon::Undo) {
                1.0
            } else {
                -1.0
            };
            let r = 6.0;
            let arc: Vec<Pos2> = (0..=14)
                .map(|i| {
                    let a = std::f32::consts::PI * i as f32 / 14.0;
                    pt(dir * r * a.cos(), 3.0 - r * a.sin())
                })
                .collect();
            line(arc);
            // End of the arc is at (-dir*r, 3); the head points downwards.
            let tip = pt(-dir * r, 7.0);
            line(vec![pt(-dir * r - 4.0, 2.5), tip, pt(-dir * r + 4.0, 2.5)]);
        }
        Icon::Scroll => {
            // A tall page with a down arrow inside.
            p.rect_stroke(Rect::from_center_size(c, vec2(12.0, 17.0)), 2.0, s);
            line(vec![pt(0.0, -5.0), pt(0.0, 4.0)]);
            line(vec![pt(-3.0, 1.0), pt(0.0, 4.0), pt(3.0, 1.0)]);
        }
        Icon::Pin => {
            // The app icon's pin (a filled shape egui can't draw itself): a
            // white texture per screen scale, tinted with the icon color.
            const SIZE: f32 = 19.0;
            let ctx = p.ctx();
            let px = (SIZE * ctx.pixels_per_point()).round() as u32;
            let id = egui::Id::new(("pixtack-pin-icon", px));
            let tex = ctx
                .data(|d| d.get_temp::<TextureHandle>(id))
                .unwrap_or_else(|| {
                    let t = ctx.load_texture(
                        "pin-icon",
                        crate::icon::pin_image(px),
                        egui::TextureOptions::LINEAR,
                    );
                    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
                    t
                });
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(
                tex.id(),
                Rect::from_center_size(c, vec2(SIZE, SIZE)),
                uv,
                s.color,
            );
        }
        Icon::Save => {
            // Down arrow into a tray.
            line(vec![pt(0.0, -8.0), pt(0.0, 3.0)]);
            line(vec![pt(-4.0, -1.0), pt(0.0, 3.0), pt(4.0, -1.0)]);
            line(vec![
                pt(-8.0, 2.0),
                pt(-8.0, 7.5),
                pt(8.0, 7.5),
                pt(8.0, 2.0),
            ]);
        }
        Icon::Ocr => {
            // Scan corners around a "T": text being read.
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                line(vec![
                    pt(8.0 * sx, 3.5 * sy),
                    pt(8.0 * sx, 8.0 * sy),
                    pt(3.5 * sx, 8.0 * sy),
                ]);
            }
            line(vec![pt(-4.0, -4.0), pt(4.0, -4.0)]);
            line(vec![pt(0.0, -4.0), pt(0.0, 4.5)]);
        }
        Icon::Magnify => {
            // A magnifying glass with a plus in its lens.
            let c0 = pt(-2.0, -2.0);
            p.circle_stroke(c0, 6.0, s);
            p.line_segment(
                [c0 + vec2(4.3, 4.3), pt(8.0, 8.0)],
                Stroke::new(s.width + 1.0, s.color),
            );
            p.line_segment([c0 - vec2(3.0, 0.0), c0 + vec2(3.0, 0.0)], s);
            p.line_segment([c0 - vec2(0.0, 3.0), c0 + vec2(0.0, 3.0)], s);
        }
        Icon::Qr => {
            // Three finder squares and a few dots: a QR code.
            for (x, y) in [(-8.0, -8.0), (2.0, -8.0), (-8.0, 2.0)] {
                p.rect_stroke(Rect::from_min_size(pt(x, y), vec2(6.0, 6.0)), 0.5, s);
                p.rect_filled(
                    Rect::from_min_size(pt(x + 2.0, y + 2.0), vec2(2.0, 2.0)),
                    0.0,
                    s.color,
                );
            }
            for (x, y) in [(3.0, 3.0), (6.0, 3.0), (3.0, 6.0), (6.0, 6.0), (4.5, 4.5)] {
                p.rect_filled(
                    Rect::from_center_size(pt(x, y), vec2(2.0, 2.0)),
                    0.0,
                    s.color,
                );
            }
        }
        Icon::Cancel => {
            line(vec![pt(-6.0, -6.0), pt(6.0, 6.0)]);
            line(vec![pt(6.0, -6.0), pt(-6.0, 6.0)]);
        }
        Icon::Copy => {
            // Two overlapping sheets.
            p.rect_stroke(
                Rect::from_min_size(pt(-7.0, -7.0), vec2(10.0, 11.0)),
                2.0,
                s,
            );
            p.rect_filled(
                Rect::from_min_size(pt(-3.0, -3.0), vec2(10.0, 11.0)),
                2.0,
                p.ctx().style().visuals.window_fill,
            );
            p.rect_stroke(
                Rect::from_min_size(pt(-3.0, -3.0), vec2(10.0, 11.0)),
                2.0,
                s,
            );
        }
    }
}

impl Editor {
    /// The palette under (or above) the colour button `btn` of toolbar `bar`.
    pub(super) fn color_palette(&mut self, ctx: &egui::Context, bar: Rect, btn: Rect) {
        let screen = self.bar_screen(ctx);
        let height = if self.custom_open { 330.0 } else { 120.0 };
        let (pivot, at) = if bar.max.y + 4.0 + height < screen.max.y {
            (Align2::CENTER_TOP, pos2(btn.center().x, bar.max.y + 4.0))
        } else {
            (Align2::CENTER_BOTTOM, pos2(btn.center().x, bar.min.y - 4.0))
        };
        let old = self.color;
        let mut close = false;
        let area = egui::Area::new(egui::Id::new("pixtack-color-palette"))
            .order(egui::Order::Foreground)
            .pivot(pivot)
            .fixed_pos(at)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for row in PRESET_COLORS.chunks(5) {
                        ui.horizontal(|ui| {
                            for &(name, [r, g, b]) in row {
                                let c = Color32::from_rgb(r, g, b);
                                if swatch(ui, c, self.color == c, name).clicked() {
                                    self.color = c;
                                    close = true;
                                }
                            }
                        });
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        for c in self.recent_colors.clone() {
                            if swatch(ui, c, self.color == c, "Recent custom color").clicked() {
                                self.color = c;
                                close = true;
                            }
                        }
                        let label = "Custom…";
                        if ui
                            .selectable_label(self.custom_open, label)
                            .on_hover_text("Pick any color")
                            .clicked()
                        {
                            self.custom_open = !self.custom_open;
                        }
                    });
                    if self.custom_open {
                        egui::widgets::color_picker::color_picker_color32(
                            ui,
                            &mut self.color,
                            egui::widgets::color_picker::Alpha::Opaque,
                        );
                    }
                });
            });
        // A press anywhere else (the canvas, another button) closes it.
        let outside = ctx.input(|i| {
            i.pointer.any_pressed()
                && i.pointer
                    .interact_pos()
                    .is_some_and(|p| !area.response.rect.contains(p) && !btn.contains(p))
        });
        if outside {
            close = true;
            self.swallow_press = true;
        }
        if self.color != old {
            let now = ctx.input(|i| i.time);
            self.restyle_picked(now, false, true);
        }
        if close {
            self.close_palette();
        }
    }

    /// Draw ellipses or rectangles from now on; also turns the picked shape (one undo step).
    pub(super) fn set_shape(&mut self, ellipse: bool) {
        self.ellipse = ellipse;
        let picks = self.picks();
        let change = |m: &Mark| matches!(m, Mark::Rect { ellipse: e, .. } if *e != ellipse && !is_highlight(m));
        if picks.iter().any(|&i| change(&self.marks[i])) {
            self.snapshot();
            for i in picks {
                if !change(&self.marks[i]) {
                    continue;
                }
                if let Mark::Rect { ellipse: e, .. } = &mut self.marks[i] {
                    *e = ellipse;
                }
            }
        }
    }

    /// Draw filled shapes or outlines from now on; also changes the picked shape (one undo step).
    pub(super) fn set_fill(&mut self, filled: bool) {
        self.filled = filled;
        let picks = self.picks();
        let change = |m: &Mark| matches!(m, Mark::Rect { filled: f, .. } if *f != filled && !is_highlight(m));
        if picks.iter().any(|&i| change(&self.marks[i])) {
            self.snapshot();
            for i in picks {
                if !change(&self.marks[i]) {
                    continue;
                }
                if let Mark::Rect { filled: f, .. } = &mut self.marks[i] {
                    *f = filled;
                }
            }
        }
    }

    /// Use `style` for new text, and for the picked text mark (one undo step).
    pub(super) fn set_text_style(&mut self, style: TextStyle) {
        self.text_style = style;
        let picks = self.picks();
        let change = |m: &Mark| matches!(m, Mark::Text { style: s, .. } if *s != style);
        if picks.iter().any(|&i| change(&self.marks[i])) {
            self.snapshot();
            for i in picks {
                if let Mark::Text { style: s, .. } = &mut self.marks[i] {
                    *s = style;
                }
            }
        }
    }

    /// Close the colour palette; a custom colour picked in it joins the recent ones.
    pub(super) fn close_palette(&mut self) {
        self.palette_open = false;
        self.custom_open = false;
        let c = self.color;
        let preset = PRESET_COLORS
            .iter()
            .any(|&(_, [r, g, b])| c == Color32::from_rgb(r, g, b));
        if !preset {
            self.recent_colors.retain(|&r| r != c);
            self.recent_colors.insert(0, c);
            self.recent_colors.truncate(RECENT_COLORS);
        }
    }
}
