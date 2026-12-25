//! The frame loop: keyboard, mouse, the canvas and the toolbars.

use super::*;

impl eframe::App for Editor {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame(ctx);
    }
}

impl Editor {
    /// Little preview next to the cursor while the size is being changed.
    pub(super) fn draw_size_hint(&self, ctx: &egui::Context, hover: Pos2) {
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::new("pixtack-size-hint"),
        ));
        let (diameter, label) = match self.tool {
            Tool::Text => (self.text_size(), format!("{:.0} pt", self.text_size())),
            Tool::Marker => (self.width * 4.0, format!("{:.1}", self.width)),
            Tool::Step => (step_radius(self.width) * 2.0, format!("{:.1}", self.width)),
            Tool::Magnify => (
                magnify_radius(self.width) * 2.0,
                format!("{:.1}", self.width),
            ),
            Tool::Eraser => (self.width * ERASER_SCALE, format!("{:.1}", self.width)),
            Tool::Mosaic | Tool::Blur => (
                self.width * 2.0 + 6.0,
                format!("strength {:.1}", self.width),
            ),
            _ => (self.width, format!("{:.1}", self.width)),
        };
        let c = hover + vec2(diameter / 2.0 + 22.0, -diameter / 2.0 - 14.0);
        let dot = if matches!(
            self.tool,
            Tool::Mosaic | Tool::Blur | Tool::Text | Tool::Eraser
        ) {
            Color32::from_gray(230)
        } else {
            self.color
        };
        p.circle(
            c,
            diameter / 2.0 + 2.0,
            Color32::from_black_alpha(160),
            Stroke::NONE,
        );
        p.circle_filled(c, (diameter / 2.0).max(1.0), dot);
        let at = c + vec2(diameter / 2.0 + 8.0, 0.0);
        let font = FontId::proportional(12.0);
        p.text(
            at + vec2(1.0, 1.0),
            Align2::LEFT_CENTER,
            &label,
            font.clone(),
            Color32::BLACK,
        );
        p.text(at, Align2::LEFT_CENTER, &label, font, Color32::WHITE);
    }

    /// The OCR message, centred on the selection.
    pub(super) fn draw_notice(&self, ctx: &egui::Context) {
        let Some((msg, _)) = &self.notice else { return };
        let at = self
            .selection
            .map_or(ctx.screen_rect().center(), |r| r.center());
        egui::Area::new(egui::Id::new("pixtack-notice"))
            .order(egui::Order::Tooltip)
            .pivot(Align2::CENTER_CENTER)
            .fixed_pos(at)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.label(egui::RichText::new(msg).size(15.0).strong());
                });
            });
    }

    /// The magnifier next to the cursor: zoomed pixels, position and color.
    pub(super) fn draw_magnifier(&self, ctx: &egui::Context, tex_id: egui::TextureId, hover: Pos2) {
        const N: i64 = 15; // pixels across (odd, so there's a centre pixel)
        const CELL: f32 = 8.0;
        let size = N as f32 * CELL;
        let info_h = 54.0;
        let screen = self.screen_at(ctx, hover);

        let (px, py) = self.pixel_at(hover);
        let (w, h) = (self.shot().width as f32, self.shot().height as f32);
        let half = (N / 2) as f32;
        let uv = Rect::from_min_max(
            pos2((px as f32 - half) / w, (py as f32 - half) / h),
            pos2((px as f32 + half + 1.0) / w, (py as f32 + half + 1.0) / h),
        );

        let mut at = hover + vec2(20.0, 20.0);
        if at.x + size > screen.max.x {
            at.x = hover.x - 20.0 - size;
        }
        if at.y + size + info_h > screen.max.y {
            at.y = hover.y - 20.0 - size - info_h;
        }
        let mag = Rect::from_min_size(at, vec2(size, size));
        let info = Rect::from_min_size(pos2(at.x, mag.max.y), vec2(size, info_h));

        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::new("pixtack-magnifier"),
        ));
        p.rect_filled(
            mag.union(info).expand(1.0),
            0.0,
            Color32::from_black_alpha(220),
        );
        p.image(tex_id, mag, uv, Color32::WHITE);

        // Crosshair through the centre pixel.
        let tint = Color32::from_rgba_unmultiplied(0, 174, 255, 70);
        let c0 = at + vec2(half * CELL, half * CELL);
        p.rect_filled(
            Rect::from_min_size(pos2(mag.min.x, c0.y), vec2(size, CELL)),
            0.0,
            tint,
        );
        p.rect_filled(
            Rect::from_min_size(pos2(c0.x, mag.min.y), vec2(CELL, size)),
            0.0,
            tint,
        );
        p.rect_stroke(
            Rect::from_min_size(c0, vec2(CELL, CELL)),
            0.0,
            Stroke::new(1.0_f32, Color32::WHITE),
        );
        p.rect_stroke(mag, 0.0, Stroke::new(1.0_f32, ACCENT));

        let i = ((py * self.shot().width + px) * 4) as usize;
        let swatch = Color32::from_rgb(
            self.shot().rgba[i],
            self.shot().rgba[i + 1],
            self.shot().rgba[i + 2],
        );
        let font = FontId::proportional(12.0);
        let line = |n: f32| pos2(info.min.x + 6.0, info.min.y + 4.0 + n * 16.0);
        p.text(
            line(0.0),
            Align2::LEFT_TOP,
            format!("({px}, {py})"),
            font.clone(),
            Color32::WHITE,
        );
        let sw = Rect::from_min_size(line(1.0) + vec2(0.0, 1.0), vec2(12.0, 12.0));
        p.rect_filled(sw, 2.0, swatch);
        p.rect_stroke(sw, 2.0, Stroke::new(1.0_f32, Color32::WHITE));
        p.text(
            line(1.0) + vec2(18.0, 0.0),
            Align2::LEFT_TOP,
            self.color_text(px, py),
            font.clone(),
            Color32::WHITE,
        );
        p.text(
            line(2.0),
            Align2::LEFT_TOP,
            "C copy  ·  Shift HEX/RGB",
            font,
            Color32::from_gray(170),
        );
    }

    pub(super) fn cursor(&self, ctx: &egui::Context, sel: Rect, hover: Pos2) -> CursorIcon {
        match self.drag {
            Drag::Resize(e) | Drag::ResizeMark { edges: e, .. } => return edge_cursor(e),
            Drag::ResizeText { anchor, start, .. } => return corner_cursor(start, anchor),
            Drag::Move { .. } | Drag::Bend(_) | Drag::MoveMark { .. } | Drag::LineEnd { .. } => {
                return CursorIcon::Grabbing
            }
            Drag::Draw | Drag::PickArea { .. } => return CursorIcon::Crosshair,
            Drag::None => {}
        }
        if self.tool != Tool::Eraser {
            if let Some((_, e)) = self.mark_grip_at(hover) {
                return edge_cursor(e);
            }
            if let Some((_, r, anchor)) = self.text_grip_at(ctx, hover) {
                return corner_cursor(r, anchor);
            }
            if self.line_end_at(hover).is_some() {
                return CursorIcon::Grab;
            }
        }
        if let Some(e) = grip_at(sel, hover) {
            return edge_cursor(e);
        }
        if self.tool == Tool::Eraser && sel.contains(hover) {
            return CursorIcon::Crosshair; // plus the brush circle
        }
        if self.bend_handle_at(hover).is_some() {
            return CursorIcon::Grab;
        }
        if sel.contains(hover) && self.hit_mark(ctx, hover).is_some() {
            return CursorIcon::Move;
        }
        if !sel.contains(hover) {
            return CursorIcon::Default;
        }
        match self.tool {
            Tool::Select => CursorIcon::Move,
            Tool::Text => CursorIcon::Text,
            _ => CursorIcon::Crosshair,
        }
    }

    /// One frame of the editor (separate from `update` so tests can drive it).
    pub(super) fn frame(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let dragging = !matches!(self.drag, Drag::None);
        if self.texture.is_none()
            || (self.effects_dirty && (!dragging || now - self.effects_built_at >= 0.04))
        {
            self.rebuild_effects(ctx);
            self.effects_built_at = now;
        }
        if self.effects_dirty {
            ctx.request_repaint(); // a throttled rebuild is still pending
        }
        let tex_id = self.texture.as_ref().unwrap().id();
        if let Some(p) = &mut self.placement {
            p.frame(ctx);
        }
        let whole = ctx.screen_rect();
        // Toolbars stay on the monitor of the selection.
        let screen = self.bar_screen(ctx);
        self.poll_ocr(ctx, now);

        // ---- keyboard ----
        let typing = self.typing.is_some();
        let f3_global = self.poll_f3(ctx);
        let pin_key = self.settings.pin_hotkey.clone();
        let mut keys = ctx.input(|i| {
            let cmd = i.modifiers.command || i.modifiers.ctrl;
            let mut arrows = Vec2::ZERO;
            if i.key_pressed(Key::ArrowLeft) {
                arrows.x -= 1.0;
            }
            if i.key_pressed(Key::ArrowRight) {
                arrows.x += 1.0;
            }
            if i.key_pressed(Key::ArrowUp) {
                arrows.y -= 1.0;
            }
            if i.key_pressed(Key::ArrowDown) {
                arrows.y += 1.0;
            }
            Keys {
                esc: i.key_pressed(Key::Escape),
                enter: i.key_pressed(Key::Enter),
                // egui turns Ctrl+C into a Copy event, so check both.
                copy: (cmd && i.key_pressed(Key::C))
                    || i.events.iter().any(|e| matches!(e, egui::Event::Copy)),
                save: cmd && i.key_pressed(Key::S),
                // Reaches the window when no daemon holds it as a global hotkey.
                pin: pin_key.pressed_in(i),
                ocr: cmd && i.key_pressed(Key::T),
                undo: cmd && !i.modifiers.shift && i.key_pressed(Key::Z),
                redo: cmd
                    && (i.key_pressed(Key::Y) || (i.modifiers.shift && i.key_pressed(Key::Z))),
                arrows,
                resize: cmd,
                big: i.modifiers.shift,
                pick: !cmd && i.key_pressed(Key::C),
                delete: i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace),
                shift: i.modifiers.shift,
                alt: i.modifiers.alt,
                select_all: cmd && i.key_pressed(Key::A),
                duplicate: cmd && i.key_pressed(Key::D),
            }
        });

        keys.pin |= f3_global;

        // Magnifier: always while choosing a region; hold Alt to show it while editing.
        let hover_pos = ctx.input(|i| i.pointer.hover_pos());
        if hover_pos.is_some() {
            self.start_cursor = None; // the real pointer from now on
        }
        // The overlay is drawn pixel for pixel, so capture pixels / pixels-per-point.
        let ppp = ctx.pixels_per_point();
        let hover_pos = hover_pos.or(self.start_cursor.map(|c| c / ppp));
        let magnifier = !typing && (!self.editing || keys.alt) && hover_pos.is_some();
        if magnifier {
            if keys.shift && !self.prev_shift {
                self.color_hex = !self.color_hex;
            }
            if keys.pick {
                let (x, y) = self.pixel_at(hover_pos.unwrap());
                let text = self.color_text(x, y);
                return self.finish_color(ctx, text);
            }
        }
        self.prev_shift = keys.shift;
        self.shift_down = keys.shift;

        if typing {
            // While typing, keys go to the text box; Esc just finishes the text.
            if keys.esc {
                self.commit_text();
            }
        } else if keys.esc && self.palette_open {
            self.close_palette();
        } else {
            // Esc with shapes picked only unpicks them; the next Esc cancels.
            if keys.esc && self.editing && !self.picks().is_empty() {
                self.unpick();
            } else if keys.esc {
                return self.finish(ctx, None);
            }
            if self.editing {
                if keys.enter || keys.copy {
                    return self.finish(ctx, Some(Action::Copy));
                }
                if keys.save {
                    return self.finish(ctx, Some(Action::Save));
                }
                if keys.pin {
                    return self.finish(ctx, Some(Action::Pin));
                }
                if keys.ocr && crate::ocr::AVAILABLE {
                    self.start_ocr(ctx);
                }
                if keys.undo {
                    self.undo();
                }
                if keys.redo {
                    self.redo();
                }
                if keys.delete {
                    self.delete_picked();
                }
                if keys.select_all {
                    let all = (0..self.marks.len()).filter(|&i| !is_erase(self.marks.get(i)));
                    self.pick_all(all.collect());
                }
                if keys.duplicate {
                    self.duplicate_picked();
                }
                let picks = self.picks();
                let picked = self.single_pick();
                if let (false, true, false) =
                    (picks.is_empty(), keys.arrows != Vec2::ZERO, keys.resize)
                {
                    // Picked marks: arrow keys nudge them instead of the region.
                    let px = if keys.big { 10.0 } else { 1.0 };
                    self.snapshot();
                    for i in picks {
                        translate_mark(&mut self.marks[i], keys.arrows * (px / self.scale));
                        if matches!(self.marks[i], Mark::Effect { .. }) {
                            self.effects_dirty = true;
                        }
                    }
                } else if let Some((i, r)) = picked
                    .filter(|_| keys.resize && keys.arrows != Vec2::ZERO)
                    .and_then(|i| mark_box(&self.marks[i]).map(|r| (i, r)))
                {
                    // A picked box: Ctrl + arrows resize it (its right / bottom edge).
                    let px = if keys.big { 10.0 } else { 1.0 };
                    let d = keys.arrows * (px / self.scale);
                    let max = (r.max + d).max(r.min + vec2(1.0, 1.0) / self.scale);
                    self.snapshot();
                    if let Mark::Rect { a, b, .. } | Mark::Effect { a, b, .. } = &mut self.marks[i]
                    {
                        (*a, *b) = (r.min, max);
                    }
                    if matches!(self.marks[i], Mark::Effect { .. }) {
                        self.effects_dirty = true;
                    }
                } else if let (Some(sel), true) = (self.selection, keys.arrows != Vec2::ZERO) {
                    // Arrow keys: move 1px (Shift: 10px). With Ctrl/Cmd: resize instead.
                    let px = if keys.big { 10.0 } else { 1.0 };
                    let d = keys.arrows * (px / self.scale);
                    let r = if keys.resize {
                        let min_size = vec2(1.0, 1.0) / self.scale;
                        Rect::from_min_max(sel.min, (sel.max + d).max(sel.min + min_size))
                            .intersect(whole)
                    } else {
                        keep_inside(sel.translate(d), whole)
                    };
                    self.selection = Some(r);
                }
            }
        }

        // ---- scroll wheel: change size / strength of the current tool ----
        let (mut scroll, now, ctrl) =
            ctx.input(|i| (i.raw_scroll_delta.y, i.time, i.modifiers.command));
        // Tall image: the wheel scrolls it; Ctrl + wheel changes the size instead.
        if let (Some(offset), false) = (self.tall, ctrl) {
            if scroll != 0.0 {
                let view_h = ctx.screen_rect().height() - TALL_TOP - TALL_BOTTOM;
                let img_h = self.shot().height as f32 / self.tall_scale(ctx);
                let max = (img_h - view_h).max(0.0);
                let new = (offset - scroll).clamp(0.0, max);
                self.pan(vec2(0.0, offset - new));
                self.tall = Some(new);
            }
            scroll = 0.0;
        }
        let has_pick = self.picked.is_some_and(|i| i < self.marks.len());
        if self.editing && (self.tool != Tool::Select || has_pick) && scroll != 0.0 {
            // ~0.5 per mouse-wheel notch; touchpads scroll smoothly.
            self.width = (self.width + scroll * 0.01).clamp(1.0, 12.0);
            if self.current.is_some() {
                self.apply_width_to_current(); // still drawing it
            } else {
                self.restyle_picked(now, true, false); // the last drawn / clicked mark
            }
            self.size_hint_until = now + 0.8;
        }

        let mut action: Option<Action> = None;
        let mut cancel = false;

        // ---- canvas ----
        egui::CentralPanel::default()
            .frame(egui::Frame::none())
            .show(ctx, |ui| {
                let (resp, painter) =
                    ui.allocate_painter(ui.available_size(), egui::Sense::click_and_drag());
                let full = match self.tall {
                    // The window is a little taller than the monitor (see `run_with`):
                    // keep the screenshot at its own proportions, pixel for pixel.
                    None => {
                        let shot = self.shot();
                        let h = resp.rect.width() * shot.height as f32 / shot.width.max(1) as f32;
                        Rect::from_min_size(resp.rect.min, vec2(resp.rect.width(), h))
                    }
                    Some(offset) => {
                        // Real size (or narrower to fit), centred, scrolled by `offset`.
                        painter.rect_filled(resp.rect, 0.0, Color32::from_gray(38));
                        let s = self.tall_scale(ctx);
                        let size = vec2(self.shot().width as f32, self.shot().height as f32) / s;
                        let x = resp.rect.center().x - size.x / 2.0;
                        Rect::from_min_size(pos2(x, resp.rect.min.y + TALL_TOP - offset), size)
                    }
                };
                self.origin = full.min;
                self.scale = self.shot().width as f32 / full.width().max(1.0);
                if let Some([x0, y0, x1, y1]) = self.preset.take() {
                    let to_pt = |x: f32, y: f32| full.min + vec2(x, y) / self.scale;
                    self.selection = Some(Rect::from_min_max(to_pt(x0, y0), to_pt(x1, y1)));
                    self.editing = true;
                }

                painter.image(
                    tex_id,
                    full,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );

                let pointer = resp.interact_pointer_pos();
                let press_origin = ctx.input(|i| i.pointer.press_origin());
                let hover = hover_pos;

                let mut hover_window = None;
                if !self.editing {
                    // Step 1: hover highlights a window (click takes it), or drag a region.
                    ctx.set_cursor_icon(CursorIcon::Crosshair);
                    if self.selection.is_none() {
                        hover_window = hover.map(|h| {
                            self.window_at(h)
                                .or_else(|| self.monitor_at(h))
                                .unwrap_or(full)
                        });
                    }
                    if resp.clicked() {
                        if let Some(r) = hover_window {
                            self.selection = Some(r.intersect(full));
                            self.editing = true;
                        }
                    }
                    if resp.dragged() {
                        if let (Some(o), Some(p)) = (press_origin, pointer) {
                            self.selection = Some(Rect::from_two_pos(o, p));
                        }
                    }
                    if resp.drag_stopped() {
                        match self.selection {
                            Some(r) if r.width() > 3.0 && r.height() > 3.0 => self.editing = true,
                            _ => self.selection = None,
                        }
                    }
                    if resp.secondary_clicked() {
                        cancel = true;
                    }
                } else if self.palette_open || self.swallow_press {
                    // A click outside the open palette only closes it.
                    if self.swallow_press && !ctx.input(|i| i.pointer.any_down()) {
                        self.swallow_press = false;
                    }
                } else if let Some(sel) = self.selection {
                    // Step 2: adjust the region and draw inside it.
                    if let Some(h) = hover {
                        ctx.set_cursor_icon(self.cursor(ctx, sel, h));
                    }
                    if resp.drag_started() {
                        if let Some(o) = press_origin {
                            self.commit_text();
                            self.drag = self.begin_drag(ctx, sel, o);
                        }
                    }
                    if resp.dragged() {
                        if let Some(p) = pointer {
                            self.continue_drag(p, full);
                        }
                    }
                    if resp.drag_stopped() {
                        self.finish_pick_area(ctx);
                        self.end_drag();
                    }
                    if resp.clicked() {
                        let at = pointer.filter(|p| sel.contains(*p));
                        if self.tool == Tool::Text {
                            self.commit_text();
                            // Clicking existing text edits it; elsewhere starts new text.
                            let hit = at.and_then(|p| self.hit_mark(ctx, p));
                            match hit {
                                Some(i) if matches!(self.marks[i], Mark::Text { .. }) => {
                                    self.reedit_text(i)
                                }
                                _ => {
                                    if let Some(p) = at {
                                        self.start_text(p);
                                    }
                                }
                            }
                        } else {
                            match at.and_then(|p| self.hit_mark(ctx, p)) {
                                Some(i) if self.shift_down => self.toggle_pick(i),
                                Some(i) => self.pick(i),
                                None if self.shift_down => {} // keep the picks
                                None => match (self.tool, at.and_then(|p| self.new_mark(p))) {
                                    (Tool::Step, Some(m)) => {
                                        self.push_mark(m);
                                        self.pick(self.marks.len() - 1);
                                    }
                                    (Tool::Magnify, Some(mut m)) => {
                                        self.place_bubble(&mut m);
                                        self.push_mark(m);
                                        self.pick(self.marks.len() - 1);
                                    }
                                    _ => self.unpick(),
                                },
                            }
                        }
                    }
                    if resp.double_clicked() && self.tool != Tool::Text {
                        action = Some(Action::Copy);
                    }
                    if resp.secondary_clicked() {
                        cancel = true;
                    }
                }

                // Dim everything outside the selection.
                let dim = Color32::from_black_alpha(120);
                let Some(sel) = self.selection.or(hover_window) else {
                    painter.rect_filled(full, 0.0, dim);
                    return;
                };
                let top = Rect::from_min_max(full.min, pos2(full.max.x, sel.min.y));
                let bottom = Rect::from_min_max(pos2(full.min.x, sel.max.y), full.max);
                let left =
                    Rect::from_min_max(pos2(full.min.x, sel.min.y), pos2(sel.min.x, sel.max.y));
                let right =
                    Rect::from_min_max(pos2(sel.max.x, sel.min.y), pos2(full.max.x, sel.max.y));
                for r in [top, bottom, left, right] {
                    painter.rect_filled(r, 0.0, dim);
                }

                let clipped = painter.with_clip_rect(sel);
                for m in &self.marks {
                    if !matches!(m, Mark::Effect { .. }) {
                        paint_mark(&clipped, m, (tex_id, full));
                    }
                }
                if let Some(m) = &self.current {
                    paint_mark(&clipped, m, (tex_id, full));
                }
                // The eraser's brush, so you see what it will wipe.
                if let Some(Mark::EraseArea { a, b }) = &self.current {
                    let r = Rect::from_two_pos(*a, *b);
                    clipped.rect_stroke(
                        r,
                        0.0,
                        Stroke::new(3.0_f32, Color32::from_black_alpha(140)),
                    );
                    clipped.rect_stroke(r, 0.0, Stroke::new(1.2_f32, Color32::WHITE));
                }
                if let (true, Tool::Eraser, false, Some(h)) =
                    (self.editing, self.tool, self.eraser_area, hover)
                {
                    if sel.contains(h) && grip_at(sel, h).is_none() {
                        let r = self.width * ERASER_SCALE / 2.0;
                        painter.circle_stroke(
                            h,
                            r,
                            Stroke::new(3.0_f32, Color32::from_black_alpha(140)),
                        );
                        painter.circle_stroke(h, r, Stroke::new(1.2_f32, Color32::WHITE));
                    }
                }

                // Dashed outline around the picked mark and the one under the mouse
                // (while dragging a mark: around that one).
                let dragged = match self.drag {
                    Drag::MoveMark { index, .. }
                    | Drag::ResizeMark { index, .. }
                    | Drag::ResizeText { index, .. }
                    | Drag::LineEnd { index, .. } => Some(index),
                    _ => None,
                };
                if self.editing && (matches!(self.drag, Drag::None) || dragged.is_some()) {
                    let hovered = match dragged {
                        Some(_) => None,
                        None => hover
                            .filter(|h| sel.contains(*h))
                            .and_then(|h| self.hit_mark(ctx, h)),
                    };
                    let mut outlined: Vec<(Option<usize>, Color32)> = self
                        .picks()
                        .into_iter()
                        .map(|i| (Some(i), ACCENT))
                        .collect();
                    outlined.push((dragged, ACCENT));
                    outlined.push((hovered, Color32::from_white_alpha(200)));
                    for (i, color) in outlined {
                        if let Some(m) = i.and_then(|i| self.marks.get(i)) {
                            let r = mark_bounds(ctx, m).expand(4.0);
                            let pts = [
                                r.left_top(),
                                r.right_top(),
                                r.right_bottom(),
                                r.left_bottom(),
                                r.left_top(),
                            ];
                            clipped.extend(egui::Shape::dashed_line(
                                &pts,
                                Stroke::new(1.0_f32, color),
                                4.0,
                                3.0,
                            ));
                        }
                    }
                }

                if let Drag::PickArea { from, to } = self.drag {
                    let r = Rect::from_two_pos(from, to);
                    clipped.rect_filled(r, 0.0, ACCENT.gamma_multiply(0.15));
                    clipped.rect_stroke(r, 0.0, Stroke::new(1.0_f32, ACCENT));
                }

                // On-screen-only helpers: bend dots, border, resize grips, size label.
                if self.editing {
                    for m in &self.marks {
                        if let Mark::Line { mid, .. } = m {
                            clipped.circle(
                                *mid,
                                HANDLE_RADIUS,
                                Color32::WHITE,
                                Stroke::new(1.5_f32, ACCENT),
                            );
                        }
                    }
                }
                painter.rect_stroke(sel, 0.0, Stroke::new(1.5_f32, ACCENT));
                if self.editing {
                    for (g, _) in grips(sel) {
                        let r = Rect::from_center_size(g, vec2(GRIP * 2.0, GRIP * 2.0));
                        painter.rect_filled(r, 0.0, Color32::WHITE);
                        painter.rect_stroke(r, 0.0, Stroke::new(1.0_f32, ACCENT));
                    }
                    // Grips on the picked box, to resize it.
                    let picked_box = self.single_pick().and_then(|i| mark_box(&self.marks[i]));
                    if let (Some(b), true) = (picked_box, self.tool != Tool::Eraser) {
                        for (g, _) in grips(b) {
                            let r = Rect::from_center_size(g, vec2(GRIP * 2.0, GRIP * 2.0));
                            painter.rect_filled(r, 0.0, ACCENT);
                            painter.rect_stroke(r, 0.0, Stroke::new(1.0_f32, Color32::WHITE));
                        }
                    }
                    // Corner grips on the picked text, to change its size.
                    if let (Some((_, r)), true) =
                        (self.picked_text_bounds(ctx), self.tool != Tool::Eraser)
                    {
                        for g in text_corners(r.expand(4.0)) {
                            let r = Rect::from_center_size(g, vec2(GRIP * 2.0, GRIP * 2.0));
                            painter.rect_filled(r, 0.0, ACCENT);
                            painter.rect_stroke(r, 0.0, Stroke::new(1.0_f32, Color32::WHITE));
                        }
                    }
                    // End handles on the picked line / arrow, to drag its ends.
                    let picked_line = self.single_pick().and_then(|i| self.marks.get(i));
                    if let (Some(Mark::Line { a, b, .. }), true) =
                        (picked_line, self.tool != Tool::Eraser)
                    {
                        for end in [*a, *b] {
                            painter.circle(
                                end,
                                GRIP + 1.0,
                                ACCENT,
                                Stroke::new(1.0_f32, Color32::WHITE),
                            );
                        }
                    }
                }
                let (x0, y0, x1, y1) = self.px_rect(sel);
                let label = format!("{} × {}   ({}, {})", x1 - x0, y1 - y0, x0, y0);
                let at = pos2(sel.min.x, (sel.min.y - 6.0).max(full.min.y + 16.0));
                let font = FontId::proportional(13.0);
                painter.text(
                    at + vec2(1.0, 1.0),
                    Align2::LEFT_BOTTOM,
                    &label,
                    font.clone(),
                    Color32::BLACK,
                );
                painter.text(at, Align2::LEFT_BOTTOM, &label, font, Color32::WHITE);
            });

        if now < self.size_hint_until {
            if let Some(h) = hover_pos {
                self.draw_size_hint(ctx, h);
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }

        if let (true, Some(h)) = (magnifier, hover_pos) {
            self.draw_magnifier(ctx, tex_id, h);
        }

        // ---- text being typed ----
        let mut commit = false;
        let text_font = FontId::proportional(self.text_size());
        let text_color = self.color;
        if let Some(t) = self.typing.as_mut() {
            egui::Area::new(egui::Id::new(("pixtack-text", t.id)))
                .order(egui::Order::Foreground)
                .fixed_pos(t.pos)
                .show(ctx, |ui| {
                    // Lay out without wrapping so it matches the exported image.
                    let mut layouter = |ui: &egui::Ui, text: &str, _wrap: f32| {
                        ui.fonts(|f| {
                            f.layout_no_wrap(text.to_owned(), text_font.clone(), text_color)
                        })
                    };
                    let resp = ui.add(
                        egui::TextEdit::multiline(&mut t.text)
                            .frame(false)
                            .margin(egui::Margin::ZERO)
                            .desired_rows(1)
                            .desired_width(40.0)
                            .clip_text(false)
                            .layouter(&mut layouter),
                    );
                    ui.painter().rect_stroke(
                        resp.rect.expand(3.0),
                        0.0,
                        Stroke::new(1.0_f32, Color32::from_white_alpha(200)),
                    );
                    if t.want_focus {
                        resp.request_focus();
                        t.want_focus = false;
                    } else if resp.lost_focus() {
                        commit = true;
                    }
                });
        }
        if commit {
            self.commit_text();
        }

        // ---- toolbar (only after a region is chosen) ----
        if let (true, Some(sel)) = (self.editing, self.selection) {
            let bar_h = 40.0;
            let (pivot, at) = if sel.max.y + bar_h + 8.0 < screen.max.y {
                (Align2::RIGHT_TOP, pos2(sel.max.x, sel.max.y + 6.0))
            } else {
                // Below the screen (e.g. a tall image): keep it at the screen's bottom.
                let y = sel.max.y.min(screen.max.y - 2.0) - 6.0;
                (
                    Align2::RIGHT_BOTTOM,
                    pos2(sel.max.x.min(screen.max.x - 6.0), y),
                )
            };

            let mut eraser_btn: Option<Rect> = None;
            let mut marker_btn: Option<Rect> = None;
            let mut color_btn: Option<Rect> = None;
            let mut text_btn: Option<Rect> = None;
            let mut shape_btn: Option<Rect> = None;
            let bar = egui::Area::new(egui::Id::new("pixtack-toolbar"))
                .order(egui::Order::Foreground)
                .pivot(pivot)
                .fixed_pos(at)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for (t, icon, tip) in [
                                (
                                    Tool::Select,
                                    Icon::Move,
                                    "Move: drag the region. Shift+drag or Shift+click to pick                                      several shapes, Ctrl+A picks all, Ctrl+D duplicates",
                                ),
                                (
                                    Tool::Rect,
                                    if self.ellipse { Icon::Ellipse } else { Icon::Rect },
                                    "Shape: rectangle or ellipse (the options under this button; \
                                     Shift: square or circle)",
                                ),
                                (Tool::Line, Icon::Line, "Line: drag the middle dot to bend (Shift: straight)"),
                                (Tool::Arrow, Icon::Arrow, "Arrow: drag the middle dot to bend (Shift: straight)"),
                                (Tool::Pen, Icon::Pen, "Pen"),
                                (
                                    Tool::Marker,
                                    Icon::Marker,
                                    "Marker (highlighter): Freehand or Area, the options under this button",
                                ),
                                (
                                    Tool::Eraser,
                                    Icon::Eraser,
                                    "Eraser: wipe away drawings, mosaic and blur \
                                     (Brush or Area: the options under this button)",
                                ),
                                (Tool::Text, Icon::Text, "Text: click to type"),
                                (Tool::Mosaic, Icon::Mosaic, "Mosaic: pixelate an area"),
                                (Tool::Blur, Icon::Blur, "Blur an area"),
                                (Tool::Step, Icon::Step, "Numbered steps: click to add 1, 2, 3…"),
                                (
                                    Tool::Magnify,
                                    Icon::Magnify,
                                    "Zoom bubble: click a spot to show it bigger, \
                                     or drag from it to where the bubble goes",
                                ),
                            ] {
                                let resp = icon_toggle(ui, icon, tip, self.tool == t);
                                if t == Tool::Eraser {
                                    eraser_btn = Some(resp.rect);
                                }
                                if t == Tool::Marker {
                                    marker_btn = Some(resp.rect);
                                }
                                if t == Tool::Text {
                                    text_btn = Some(resp.rect);
                                }
                                if t == Tool::Rect {
                                    shape_btn = Some(resp.rect);
                                }
                                if resp.clicked() {
                                    self.commit_text();
                                    // Clicking the active tool again goes back to Move.
                                    self.tool = if self.tool == t { Tool::Select } else { t };
                                }
                            }
                            ui.separator();
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.spacing_mut().interact_size.y = ICON_BTN - 8.0;
                            let (old_color, old_width) = (self.color, self.width);
                            if self.tool != Tool::Eraser {
                                // The eraser has no color (its Brush/Area options sit under it).
                                let resp = color_button(ui, self.color, self.palette_open, "Color");
                                if resp.clicked() {
                                    if self.palette_open {
                                        self.close_palette();
                                    } else {
                                        self.palette_open = true;
                                    }
                                }
                                color_btn = Some(resp.rect);
                            }
                            let area_tool = (self.tool == Tool::Eraser && self.eraser_area)
                                || (self.tool == Tool::Marker && self.marker_area);
                            if !area_tool {
                                ui.spacing_mut().slider_width = 64.0;
                                ui.add(
                                    egui::Slider::new(&mut self.width, 1.0..=12.0)
                                        .show_value(false),
                                )
                                .on_hover_text("Size / strength (or mouse wheel)");
                            }
                            // Changes also apply to the picked mark.
                            let (color, size) = (self.color != old_color, self.width != old_width);
                            if color || size {
                                let now = ui.input(|i| i.time);
                                self.restyle_picked(now, size, color);
                            }
                        });
                    });
                });

            // ---- eraser options: a small bar right under (or above) the Eraser button ----
            if let (Tool::Eraser, Some(btn)) = (self.tool, eraser_btn) {
                let bar = bar.response.rect;
                let (pivot, at) = if bar.max.y + 4.0 + ICON_BTN + 16.0 < screen.max.y {
                    (Align2::CENTER_TOP, pos2(btn.center().x, bar.max.y + 4.0))
                } else {
                    (Align2::CENTER_BOTTOM, pos2(btn.center().x, bar.min.y - 4.0))
                };
                egui::Area::new(egui::Id::new("pixtack-eraser-options"))
                    .order(egui::Order::Foreground)
                    .pivot(pivot)
                    .fixed_pos(at)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                let area = self.eraser_area;
                                let brush_tip = "Brush: erase along the mouse, like a pen";
                                if icon_toggle(ui, Icon::EraseBrush, brush_tip, !area).clicked() {
                                    self.eraser_area = false;
                                }
                                let area_tip =
                                    "Area: drag a rectangle, everything inside is erased";
                                if icon_toggle(ui, Icon::EraseArea, area_tip, area).clicked() {
                                    self.eraser_area = true;
                                }
                            });
                        });
                    });
            }

            // ---- marker options: Freehand or Area, right under (or above) its button ----
            if let (Tool::Marker, Some(btn)) = (self.tool, marker_btn) {
                let bar = bar.response.rect;
                let (pivot, at) = if bar.max.y + 4.0 + ICON_BTN + 16.0 < screen.max.y {
                    (Align2::CENTER_TOP, pos2(btn.center().x, bar.max.y + 4.0))
                } else {
                    (Align2::CENTER_BOTTOM, pos2(btn.center().x, bar.min.y - 4.0))
                };
                egui::Area::new(egui::Id::new("pixtack-marker-options"))
                    .order(egui::Order::Foreground)
                    .pivot(pivot)
                    .fixed_pos(at)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                let area = self.marker_area;
                                let free_tip = "Freehand: highlight along the mouse";
                                if icon_toggle(ui, Icon::MarkerFree, free_tip, !area).clicked() {
                                    self.marker_area = false;
                                }
                                let area_tip = "Area: drag a box over what to highlight";
                                if icon_toggle(ui, Icon::MarkerArea, area_tip, area).clicked() {
                                    self.marker_area = true;
                                }
                            });
                        });
                    });
            }

            // ---- shapes: under the Shape button, with that tool or a shape picked ----
            let picked_shape = self.picks().into_iter().any(|i| {
                matches!(self.marks[i], Mark::Rect { .. }) && !is_highlight(&self.marks[i])
            });
            if let (true, Some(btn)) = (self.tool == Tool::Rect || picked_shape, shape_btn) {
                let bar = bar.response.rect;
                let (pivot, at) = if bar.max.y + 4.0 + ICON_BTN + 16.0 < screen.max.y {
                    (Align2::CENTER_TOP, pos2(btn.center().x, bar.max.y + 4.0))
                } else {
                    (Align2::CENTER_BOTTOM, pos2(btn.center().x, bar.min.y - 4.0))
                };
                egui::Area::new(egui::Id::new("pixtack-shape-options"))
                    .order(egui::Order::Foreground)
                    .pivot(pivot)
                    .fixed_pos(at)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                let e = self.ellipse;
                                if icon_toggle(ui, Icon::Rect, "Rectangle (Shift: square)", !e)
                                    .clicked()
                                {
                                    self.set_shape(false);
                                }
                                if icon_toggle(ui, Icon::Ellipse, "Ellipse (Shift: circle)", e)
                                    .clicked()
                                {
                                    self.set_shape(true);
                                }
                                ui.separator();
                                let f = self.filled;
                                if icon_toggle(ui, Icon::Outline, "Outline", !f).clicked() {
                                    self.set_fill(false);
                                }
                                if icon_toggle(ui, Icon::Filled, "Filled", f).clicked() {
                                    self.set_fill(true);
                                }
                            });
                        });
                    });
            }

            // ---- text styles: under the Text button, with the Text tool or a text picked ----
            let picked_text = self
                .picks()
                .into_iter()
                .any(|i| matches!(self.marks[i], Mark::Text { .. }));
            if let (true, Some(btn)) = (self.tool == Tool::Text || picked_text, text_btn) {
                let bar = bar.response.rect;
                let (pivot, at) = if bar.max.y + 4.0 + ICON_BTN + 16.0 < screen.max.y {
                    (Align2::CENTER_TOP, pos2(btn.center().x, bar.max.y + 4.0))
                } else {
                    (Align2::CENTER_BOTTOM, pos2(btn.center().x, bar.min.y - 4.0))
                };
                egui::Area::new(egui::Id::new("pixtack-text-options"))
                    .order(egui::Order::Foreground)
                    .pivot(pivot)
                    .fixed_pos(at)
                    .show(ctx, |ui| {
                        egui::Frame::popup(ui.style()).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for (style, icon, tip) in [
                                    (TextStyle::Plain, Icon::TextPlain, "Plain text"),
                                    (TextStyle::Outline, Icon::TextOutline, "Outlined text"),
                                    (TextStyle::Box, Icon::TextBox, "Text on a box"),
                                ] {
                                    if icon_toggle(ui, icon, tip, self.text_style == style)
                                        .clicked()
                                    {
                                        self.set_text_style(style);
                                    }
                                }
                            });
                        });
                    });
            }

            // ---- colour palette: presets, recent custom colours, full picker ----
            match color_btn {
                Some(btn) if self.palette_open => self.color_palette(ctx, bar.response.rect, btn),
                _ => {
                    self.palette_open = false; // no colour button (eraser)
                    self.custom_open = false;
                }
            }

            // ---- action icons, in a column to the right of the selection ----
            let col_w = ICON_BTN + 12.0;
            let icons = if crate::ocr::AVAILABLE { 9.0 } else { 8.0 };
            let col_h = icons * (ICON_BTN + 4.0) + 2.0 * 9.0 + 12.0;
            let top = sel
                .min
                .y
                .min(screen.max.y - col_h - 6.0)
                .max(screen.min.y + 6.0);
            let (pivot, at) = if sel.max.x + 6.0 + col_w < screen.max.x {
                (Align2::LEFT_TOP, pos2(sel.max.x + 6.0, top))
            } else {
                // No room on the right: sit just inside the selection's right edge.
                (Align2::RIGHT_TOP, pos2(sel.max.x - 6.0, top))
            };
            egui::Area::new(egui::Id::new("pixtack-actions"))
                .order(egui::Order::Foreground)
                .pivot(pivot)
                .fixed_pos(at)
                .show(ctx, |ui| {
                    egui::Frame::popup(ui.style()).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.vertical(|ui| {
                            if icon_button(ui, Icon::Undo, "Undo (Ctrl+Z)").clicked() {
                                self.undo();
                            }
                            if icon_button(ui, Icon::Redo, "Redo (Ctrl+Y)").clicked() {
                                self.redo();
                            }
                            ui.separator();
                            if icon_button(
                                ui,
                                Icon::Scroll,
                                "Scrolling capture: scroll the window yourself, \
                                 Pixtack stitches it into one long image",
                            )
                            .clicked()
                            {
                                action = Some(Action::Scroll);
                            }
                            if icon_button(ui, Icon::Pin, "Pin on top (F3)").clicked() {
                                action = Some(Action::Pin);
                            }
                            if icon_button(ui, Icon::Save, "Save (Ctrl+S)").clicked() {
                                action = Some(Action::Save);
                            }
                            if crate::ocr::AVAILABLE
                                && icon_button(ui, Icon::Ocr, "Copy text (OCR) (Ctrl+T)").clicked()
                            {
                                action = Some(Action::Ocr);
                            }
                            if icon_button(ui, Icon::Qr, "Read QR code: copy what it says")
                                .clicked()
                            {
                                action = Some(Action::Qr);
                            }
                            ui.separator();
                            if icon_button(ui, Icon::Cancel, "Cancel (Esc)").clicked() {
                                cancel = true;
                            }
                            if icon_button(ui, Icon::Copy, "Copy (Enter / Ctrl+C / double-click)")
                                .clicked()
                            {
                                action = Some(Action::Copy);
                            }
                        });
                    });
                });
        }

        self.draw_notice(ctx);
        if cancel {
            self.finish(ctx, None);
        } else if matches!(action, Some(Action::Ocr)) {
            self.start_ocr(ctx);
        } else if matches!(action, Some(Action::Qr)) {
            self.read_qr(ctx);
        } else if action.is_some() {
            self.finish(ctx, action);
        }
    }
}
