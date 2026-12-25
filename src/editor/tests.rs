use super::*;

fn ctx() -> egui::Context {
    let ctx = egui::Context::default();
    let _ = ctx.run(Default::default(), |_| {}); // loads the fonts
    ctx
}

fn editor() -> Editor {
    let shot = Shot {
        width: 200,
        height: 100,
        rgba: vec![255; 200 * 100 * 4],
    };
    Editor::new(shot, Vec::new(), Arc::new(Mutex::new(None)))
}

fn line(a: Pos2, b: Pos2) -> Mark {
    Mark::Line {
        a,
        b,
        mid: a.lerp(b, 0.5),
        arrow: true,
        color: Color32::RED,
        width: 3.0,
    }
}

#[test]
fn hits_strokes_with_some_slack() {
    let ctx = ctx();
    let l = line(pos2(10.0, 10.0), pos2(110.0, 10.0));
    assert!(mark_hit(&ctx, &l, pos2(60.0, 10.0)));
    assert!(mark_hit(&ctx, &l, pos2(60.0, 15.0))); // near the line
    assert!(!mark_hit(&ctx, &l, pos2(60.0, 30.0)));
    // A bent line is hit along its curve, not along the straight chord.
    let bent = Mark::Line {
        a: pos2(0.0, 0.0),
        b: pos2(100.0, 0.0),
        mid: pos2(50.0, 40.0),
        arrow: false,
        color: Color32::RED,
        width: 3.0,
    };
    assert!(mark_hit(&ctx, &bent, pos2(50.0, 40.0)));
    assert!(!mark_hit(&ctx, &bent, pos2(50.0, 0.0)));
}

#[test]
fn rectangles_are_hit_on_the_border_only() {
    let ctx = ctx();
    let r = Mark::Rect {
        a: pos2(0.0, 0.0),
        b: pos2(100.0, 80.0),
        color: Color32::RED,
        width: 3.0,
        ellipse: false,
        filled: false,
    };
    assert!(mark_hit(&ctx, &r, pos2(0.0, 40.0)));
    assert!(mark_hit(&ctx, &r, pos2(50.0, 82.0)));
    assert!(!mark_hit(&ctx, &r, pos2(50.0, 40.0)));
}

#[test]
fn text_is_hit_inside_its_box() {
    let ctx = ctx();
    let t = Mark::Text {
        pos: pos2(10.0, 10.0),
        text: "Hello".into(),
        color: Color32::RED,
        size: 20.0,
        style: TextStyle::Plain,
    };
    assert!(mark_hit(&ctx, &t, pos2(20.0, 20.0)));
    assert!(!mark_hit(&ctx, &t, pos2(200.0, 20.0)));
    let r = mark_bounds(&ctx, &t);
    assert!(r.width() > 30.0 && r.height() > 15.0, "{r:?}");
}

#[test]
fn topmost_mark_wins() {
    let ctx = ctx();
    let mut ed = editor();
    ed.push_mark(line(pos2(0.0, 50.0), pos2(100.0, 50.0)));
    ed.push_mark(line(pos2(50.0, 0.0), pos2(50.0, 100.0)));
    assert_eq!(ed.hit_mark(&ctx, pos2(50.0, 50.0)), Some(1));
    assert_eq!(ed.hit_mark(&ctx, pos2(10.0, 50.0)), Some(0));
    assert_eq!(ed.hit_mark(&ctx, pos2(10.0, 10.0)), None);
}

#[test]
fn eraser_wipes_only_earlier_marks_and_undo_brings_them_back() {
    let mut ed = editor();
    ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
    let pen = |a: Pos2, b: Pos2, color: Color32| Mark::Pen {
        points: vec![a, b],
        color,
        width: 6.0,
    };
    ed.push_mark(pen(pos2(10.0, 50.0), pos2(190.0, 50.0), Color32::RED));
    ed.push_mark(Mark::Erase {
        points: vec![pos2(100.0, 10.0), pos2(100.0, 90.0)],
        width: 20.0,
    });
    // Drawn after the eraser stroke, so it stays.
    ed.push_mark(pen(pos2(90.0, 30.0), pos2(110.0, 30.0), Color32::BLUE));

    let px = |out: &Shot, x: u32, y: u32| {
        let i = ((y * out.width + x) * 4) as usize;
        [out.rgba[i], out.rgba[i + 1], out.rgba[i + 2]]
    };
    let out = ed.render();
    assert_eq!(
        px(&out, 100, 50),
        [255, 255, 255],
        "erased back to the screenshot"
    );
    assert_eq!(px(&out, 40, 50), [255, 0, 0], "the rest of the line stays");
    assert_eq!(px(&out, 100, 30), [0, 0, 255], "later marks aren't erased");

    ed.undo(); // the blue line
    ed.undo(); // the eraser stroke
    assert_eq!(px(&ed.render(), 100, 50), [255, 0, 0]);
}

/// A 200×100 checkerboard (so mosaic/blur visibly change it).
fn checker_editor() -> Editor {
    let mut rgba = Vec::with_capacity(200 * 100 * 4);
    for y in 0..100 {
        for x in 0..200 {
            let v = if (x / 3 + y / 3) % 2 == 0 { 0 } else { 255 };
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    let shot = Shot {
        width: 200,
        height: 100,
        rgba,
    };
    let mut ed = Editor::new(shot, Vec::new(), Arc::new(Mutex::new(None)));
    ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
    ed
}

fn pixel(shot: &Shot, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * shot.width + x) * 4) as usize;
    shot.rgba[i..i + 4].try_into().unwrap()
}

/// Rebuilding only the changed pixels gives the same image as a full rebuild,
/// and the second copy goes away when the last effect does.
#[test]
fn partial_rebuild_matches_full_rebuild() {
    let ctx = ctx();
    let mut ed = checker_editor();
    ed.rebuild_effects(&ctx);
    assert!(ed.effected.is_none(), "no copy without effects");

    let check = |ed: &mut Editor, what: &str| {
        ed.rebuild_effects(&ctx);
        let partial = ed.shot().rgba.clone();
        let (effected, px) = (ed.effected.take(), ed.effects_px.take());
        ed.rebuild_effects(&ctx); // from scratch
        assert!(ed.shot().rgba == partial, "{what}: partial rebuild differs");
        (ed.effected, ed.effects_px) = (effected, px);
    };
    let effect = |kind, a: Pos2, b: Pos2| Mark::Effect {
        a,
        b,
        kind,
        strength: 6.0,
    };
    ed.push_mark(effect(Effect::Mosaic, pos2(10.0, 10.0), pos2(90.0, 60.0)));
    check(&mut ed, "mosaic");
    ed.push_mark(effect(Effect::Blur, pos2(60.0, 30.0), pos2(150.0, 90.0)));
    check(&mut ed, "overlapping blur");
    if let Some(Mark::Effect { a, b, .. }) = ed.marks.first_mut() {
        (*a, *b) = (pos2(120.0, 5.0), pos2(195.0, 50.0)); // moved
    }
    check(&mut ed, "moved mosaic");
    ed.push_mark(Mark::Erase {
        points: vec![pos2(100.0, 0.0), pos2(130.0, 99.0)],
        width: 12.0,
    });
    check(&mut ed, "eraser stroke");
    ed.push_mark(Mark::EraseArea {
        a: pos2(0.0, 0.0),
        b: pos2(70.0, 40.0),
    });
    check(&mut ed, "eraser area");
    for n in 0..4 {
        ed.undo();
        check(&mut ed, &format!("undo {n}"));
    }
    assert!(ed.marks.is_empty());
    assert!(
        ed.effected.is_none(),
        "the copy is freed with the last effect"
    );
    assert!(ed.shot().rgba == ed.original.rgba);
}

#[test]
fn erasing_mosaic_restores_only_that_part() {
    let ctx = ctx();
    let mut ed = checker_editor();
    let mosaic = |a: Pos2, b: Pos2| Mark::Effect {
        a,
        b,
        kind: Effect::Mosaic,
        strength: 10.0,
    };
    ed.push_mark(mosaic(pos2(0.0, 0.0), pos2(200.0, 100.0)));
    // Area-erase the left part, brush-erase a stripe on the right.
    ed.push_mark(Mark::EraseArea {
        a: pos2(0.0, 0.0),
        b: pos2(60.0, 100.0),
    });
    ed.push_mark(Mark::Erase {
        points: vec![pos2(150.0, 0.0), pos2(150.0, 100.0)],
        width: 10.0,
    });
    // A mosaic drawn after the eraser isn't erased.
    ed.push_mark(mosaic(pos2(20.0, 40.0), pos2(50.0, 70.0)));
    ed.rebuild_effects(&ctx);

    let (orig, shot) = (&ed.original, ed.shot());
    let same = |x0: u32, x1: u32, y0: u32, y1: u32| {
        (y0..y1).all(|y| (x0..x1).all(|x| pixel(shot, x, y) == pixel(orig, x, y)))
    };
    assert!(same(0, 60, 0, 35), "area-erased part is the original again");
    assert!(
        same(146, 154, 0, 100),
        "brushed stripe is the original again"
    );
    assert!(!same(80, 140, 0, 100), "the rest is still mosaic");
    assert!(!same(20, 50, 40, 70), "the later mosaic stays");

    // The export matches, and undo brings the mosaic back.
    let out = ed.render();
    assert_eq!(pixel(&out, 10, 10), pixel(orig, 10, 10));
    ed.undo();
    ed.undo();
    ed.undo();
    ed.rebuild_effects(&ctx);
    assert!(!(0..60).all(|x| pixel(ed.shot(), x, 10) == pixel(&ed.original, x, 10)));
}

#[test]
fn area_eraser_wipes_marks_inside_the_rectangle() {
    let mut ed = editor();
    ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
    ed.push_mark(Mark::Pen {
        points: vec![pos2(10.0, 50.0), pos2(190.0, 50.0)],
        color: Color32::RED,
        width: 6.0,
    });
    ed.push_mark(Mark::EraseArea {
        a: pos2(80.0, 20.0),
        b: pos2(120.0, 80.0),
    });
    let out = ed.render();
    assert_eq!(pixel(&out, 100, 50), [255, 255, 255, 255]);
    assert_eq!(pixel(&out, 40, 50), [255, 0, 0, 255]);
    assert_eq!(pixel(&out, 130, 50), [255, 0, 0, 255]);
}

/// Run one editor frame with these input events.
fn drive(ed: &mut Editor, ctx: &egui::Context, events: Vec<egui::Event>) {
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
        events,
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| ed.frame(ctx));
}

/// Press at `from`, move to `to` in steps, release: a real mouse drag.
fn mouse_drag(ed: &mut Editor, ctx: &egui::Context, from: Pos2, to: Pos2) {
    use egui::{Event, PointerButton};
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    drive(ed, ctx, vec![Event::PointerMoved(from)]);
    drive(ed, ctx, vec![button(from, true)]);
    for k in 1..=10 {
        drive(
            ed,
            ctx,
            vec![Event::PointerMoved(from.lerp(to, k as f32 / 10.0))],
        );
    }
    drive(ed, ctx, vec![button(to, false)]);
    drive(ed, ctx, vec![]);
}

/// Two monitors side by side: A (0,0) 100x100 at 100 %, B (100,0) 100x100 at 200 %.
fn two_monitor_editor() -> Editor {
    let mut ed = editor(); // 200x100 capture
    ed.screens = vec![
        Screen {
            px: Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0)),
            units: [0, 0, 100, 100],
            to_points: 1.0,
        },
        Screen {
            px: Rect::from_min_size(pos2(100.0, 0.0), vec2(100.0, 100.0)),
            units: [100, 0, 100, 100],
            to_points: 0.5,
        },
    ];
    ed
}

#[test]
fn monitors_are_joined_like_the_desktop_with_dark_gaps() {
    let red = [255, 0, 0, 255].repeat(4 * 2);
    let blue = [0, 0, 255, 255].repeat(2 * 2);
    // A: 4x2 at (0, 0); B: 2x2 at (4, -1), sticking out above A.
    let parts = [
        Part {
            rgba: &red,
            width: 4,
            height: 2,
            units: [0, 0, 4, 2],
            to_points: 1.0,
        },
        Part {
            rgba: &blue,
            width: 2,
            height: 2,
            units: [4, -1, 2, 2],
            to_points: 0.5,
        },
    ];
    let (shot, screens, ratio) = join_monitors(&parts);
    assert_eq!((shot.width, shot.height, ratio), (6, 3, 1.0));
    assert_eq!(
        pixel(&shot, 0, 1),
        [255, 0, 0, 255],
        "A starts one row down"
    );
    assert_eq!(pixel(&shot, 0, 0), GAP, "above A is no monitor");
    assert_eq!(pixel(&shot, 4, 0), [0, 0, 255, 255]);
    assert_eq!(pixel(&shot, 5, 2), GAP, "below B is no monitor");
    assert_eq!(
        screens[1].px,
        Rect::from_min_size(pos2(4.0, 0.0), vec2(2.0, 2.0))
    );
}

#[test]
fn hovering_the_desktop_highlights_that_monitor() {
    let ctx = ctx();
    let mut ed = two_monitor_editor();
    drive(&mut ed, &ctx, vec![]);
    // 200x100 capture shown 800 wide: 4 points per pixel; B is x 400..800.
    click_at(&mut ed, &ctx, pos2(600.0, 200.0));
    assert_eq!(
        ed.selection,
        Some(Rect::from_min_max(pos2(400.0, 0.0), pos2(800.0, 400.0)))
    );
}

#[test]
fn scrolling_capture_uses_the_monitor_holding_most_of_the_area() {
    let ctx = ctx();
    let mut ed = two_monitor_editor();
    drive(&mut ed, &ctx, vec![]);
    // Mostly on B, a little on A.
    let job = ed.scroll_job(&ctx, [90, 10, 180, 60]);
    assert_eq!(job.monitor, (100, 0));
    assert_eq!(job.px, [0, 10, 80, 60], "cut to B, in B's own pixels");
    // B's points are half its pixels.
    assert_eq!(job.area, [50.0, 5.0, 40.0, 25.0]);
    assert_eq!(job.screen, [50.0, 0.0, 50.0, 50.0]);
}

#[test]
fn a_pin_opens_at_its_desktop_pixels() {
    let ctx = ctx();
    let mut ed = two_monitor_editor();
    ed.desktop = (-1920, 0); // e.g. a monitor left of the main one
    drive(&mut ed, &ctx, vec![]);
    // Pixels 10,5 .. 50,25 of the capture (4 points per pixel).
    ed.selection = Some(Rect::from_min_max(pos2(40.0, 20.0), pos2(200.0, 100.0)));
    ed.editing = true;
    ed.finish(&ctx, Some(Action::Pin));
    let Some(Done::Pin(img, at)) = ed.outcome.lock().unwrap().take() else {
        panic!("no pin")
    };
    assert_eq!(at, (-1910, 5));
    assert_eq!((img.width, img.height), (40, 20));
}

#[test]
fn toolbars_stay_on_the_monitor_of_the_selection() {
    let ctx = ctx();
    let mut ed = two_monitor_editor();
    drive(&mut ed, &ctx, vec![]);
    ed.selection = Some(Rect::from_min_max(pos2(500.0, 100.0), pos2(700.0, 300.0)));
    assert_eq!(
        ed.bar_screen(&ctx),
        Rect::from_min_max(pos2(400.0, 0.0), pos2(800.0, 400.0))
    );
    ed.selection = Some(Rect::from_min_max(pos2(100.0, 100.0), pos2(200.0, 300.0)));
    assert_eq!(
        ed.bar_screen(&ctx),
        Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 400.0))
    );
}

fn click_at(ed: &mut Editor, ctx: &egui::Context, p: Pos2) {
    use egui::{Event, PointerButton};
    let button = |pressed| Event::PointerButton {
        pos: p,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    drive(ed, ctx, vec![Event::PointerMoved(p)]);
    drive(ed, ctx, vec![button(true)]);
    drive(ed, ctx, vec![button(false)]);
    drive(ed, ctx, vec![]);
}

/// An editor in drawing mode with a 300×200 selection on an 800×600 screen.
#[test]
fn the_capture_time_mouse_is_used_until_the_real_pointer_arrives() {
    let ctx = ctx();
    let mut ed = editor();
    ed.start_cursor = Some(pos2(50.0, 50.0));
    drive(&mut ed, &ctx, vec![]);
    assert_eq!(
        ed.start_cursor,
        Some(pos2(50.0, 50.0)),
        "no mouse event yet"
    );
    drive(
        &mut ed,
        &ctx,
        vec![egui::Event::PointerMoved(pos2(60.0, 60.0))],
    );
    assert_eq!(ed.start_cursor, None, "egui knows the pointer now");
}

#[test]
fn the_screenshot_keeps_its_proportions_in_a_taller_window() {
    let ctx = ctx();
    let mut ed = editor(); // 200x100 shot in an 800x600 window
    drive(&mut ed, &ctx, vec![]);
    assert_eq!(ed.scale, 0.25);
    // The bottom-right pixel maps to (800, 400), not to the window's bottom.
    assert_eq!(
        ed.origin + vec2(200.0, 100.0) / ed.scale,
        pos2(800.0, 400.0)
    );
}

fn editing_editor(ctx: &egui::Context) -> Editor {
    let mut ed = editor();
    drive(&mut ed, ctx, vec![]);
    ed.selection = Some(Rect::from_min_max(pos2(100.0, 100.0), pos2(400.0, 300.0)));
    ed.editing = true;
    ed.tool = Tool::Rect;
    drive(&mut ed, ctx, vec![]);
    ed
}

#[test]
fn shift_makes_squares_and_45_degree_lines_inside_the_selection() {
    let sel = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 100.0));
    let a = pos2(10.0, 10.0);
    assert_eq!(constrain(a, pos2(40.0, 25.0), true, sel), pos2(40.0, 40.0));
    // Up-left past the selection's edge: a smaller square that fits.
    assert_eq!(constrain(a, pos2(5.0, 30.0), true, sel), pos2(0.0, 20.0));
    // Too big for the selection: shrinks but stays square.
    let q = constrain(a, pos2(95.0, 200.0), true, sel);
    assert!((q.x - q.y).abs() < 0.01 && q.y <= 100.0);
    // Lines snap to the nearest 45°.
    let h = constrain(a, pos2(60.0, 14.0), false, sel);
    assert!((h.y - 10.0).abs() < 0.01, "almost flat → flat: {h:?}");
    let d = constrain(a, pos2(50.0, 46.0), false, sel);
    assert!(
        ((d.x - a.x) - (d.y - a.y)).abs() < 0.01,
        "near diagonal → 45°: {d:?}"
    );
}

#[test]
fn shift_drag_draws_a_circle() {
    let ctx = ctx();
    let mut ed = editing_editor(&ctx);
    ed.tool = Tool::Rect;
    ed.ellipse = true;
    let sel = ed.selection.unwrap();
    ed.current = ed.new_mark(pos2(150.0, 150.0));
    ed.drag = Drag::Draw;
    ed.shift_down = true;
    ed.continue_drag(pos2(230.0, 190.0), sel);
    let Some(Mark::Rect {
        a,
        b,
        ellipse: true,
        ..
    }) = ed.current
    else {
        panic!("no ellipse")
    };
    assert_eq!((b - a).x, (b - a).y);
}

/// The exported ellipse is an outline: on the curve, not in the middle or corners.
#[test]
fn ellipse_exports_its_outline_and_is_picked_by_it() {
    let ctx = ctx();
    let mut ed = editor();
    ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
    let m = Mark::Rect {
        a: pos2(20.0, 20.0),
        b: pos2(180.0, 80.0),
        color: Color32::from_rgb(255, 0, 0),
        width: 3.0,
        ellipse: true,
        filled: false,
    };
    assert!(
        mark_hit(&ctx, &m, pos2(20.0, 50.0)),
        "left edge of the curve"
    );
    assert!(!mark_hit(&ctx, &m, pos2(100.0, 50.0)), "centre");
    assert!(!mark_hit(&ctx, &m, pos2(22.0, 22.0)), "bounding-box corner");
    ed.push_mark(m);
    let out = ed.render();
    assert_eq!(pixel(&out, 20, 50), [255, 0, 0, 255]);
    assert_eq!(pixel(&out, 100, 20), [255, 0, 0, 255]);
    assert_eq!(pixel(&out, 100, 50), [255, 255, 255, 255]);
    assert_eq!(pixel(&out, 22, 22), [255, 255, 255, 255]);
}

/// Outline and Box add the contrasting colour (black for yellow text on white).
#[test]
fn text_styles_export_outline_and_box() {
    let black_pixels = |style| {
        let mut ed = editor();
        ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
        ed.push_mark(Mark::Text {
            pos: pos2(30.0, 30.0),
            text: "Hi".into(),
            color: Color32::from_rgb(255, 220, 0),
            size: 30.0,
            style,
        });
        let out = ed.render();
        let black = out
            .rgba
            .chunks(4)
            .filter(|p| p[0] < 40 && p[1] < 40 && p[2] < 40)
            .count();
        (black, pixel(&out, 30 - 4, 32))
    };
    let (plain, _) = black_pixels(TextStyle::Plain);
    let (outline, beside_outline) = black_pixels(TextStyle::Outline);
    let (boxed, in_padding) = black_pixels(TextStyle::Box);
    assert_eq!(plain, 0);
    assert!(outline > 50, "outline drew {outline} black pixels");
    assert_eq!(
        beside_outline,
        [255, 255, 255, 255],
        "outline hugs the letters"
    );
    assert!(boxed > outline, "box fills behind the text");
    assert_eq!(
        in_padding,
        [0, 0, 0, 255],
        "the box reaches into the padding"
    );
}

/// Filled shapes export solid (smooth ellipse edge) and are picked anywhere inside.
#[test]
fn filled_shapes_export_solid_and_are_picked_inside() {
    let ctx = ctx();
    let shape = |ellipse| Mark::Rect {
        a: pos2(20.0, 20.0),
        b: pos2(180.0, 80.0),
        color: Color32::from_rgb(0, 0, 255),
        width: 3.0,
        ellipse,
        filled: true,
    };
    let (rect, ell) = (shape(false), shape(true));
    assert!(
        mark_hit(&ctx, &rect, pos2(100.0, 50.0)),
        "inside the rectangle"
    );
    assert!(
        mark_hit(&ctx, &ell, pos2(100.0, 50.0)),
        "inside the ellipse"
    );
    assert!(
        !mark_hit(&ctx, &ell, pos2(24.0, 24.0)),
        "the ellipse's corner is outside"
    );

    let render = |m| {
        let mut ed = editor();
        ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
        ed.push_mark(m);
        ed.render()
    };
    let blue = [0, 0, 255, 255];
    let white = [255, 255, 255, 255];
    let out = render(rect);
    assert_eq!(pixel(&out, 100, 50), blue);
    assert_eq!(pixel(&out, 21, 21), blue, "rectangle corners are filled");
    assert_eq!(pixel(&out, 19, 50), white);
    let out = render(ell);
    assert_eq!(pixel(&out, 100, 50), blue);
    assert_eq!(pixel(&out, 22, 50), blue, "filled up to the left edge");
    assert_eq!(pixel(&out, 22, 22), white, "corner stays clear");
    let soft = out
        .rgba
        .chunks(4)
        .filter(|p| p[0] > 20 && p[0] < 235)
        .count();
    assert!(soft > 50, "smooth (blended) edge pixels: {soft}");
}

#[test]
fn fill_switch_changes_the_picked_shape_with_undo() {
    let mut ed = editor();
    ed.push_mark(Mark::Rect {
        a: pos2(10.0, 10.0),
        b: pos2(60.0, 40.0),
        color: Color32::RED,
        width: 3.0,
        ellipse: true,
        filled: false,
    });
    ed.picked = Some(0);
    ed.set_fill(true);
    assert!(matches!(
        ed.marks[0],
        Mark::Rect {
            filled: true,
            ellipse: true,
            ..
        }
    ));
    assert!(ed.filled, "new shapes are filled too");
    ed.undo();
    assert!(matches!(ed.marks[0], Mark::Rect { filled: false, .. }));
}

#[test]
fn shape_switch_turns_the_picked_rectangle_into_an_ellipse_with_undo() {
    let mut ed = editor();
    ed.push_mark(Mark::Rect {
        a: pos2(10.0, 10.0),
        b: pos2(60.0, 40.0),
        color: Color32::RED,
        width: 3.0,
        ellipse: false,
        filled: false,
    });
    ed.picked = Some(0);
    ed.set_shape(true);
    assert!(matches!(ed.marks[0], Mark::Rect { ellipse: true, .. }));
    assert!(ed.ellipse, "new shapes are ellipses too");
    ed.undo();
    assert!(matches!(ed.marks[0], Mark::Rect { ellipse: false, .. }));
}

#[test]
fn text_style_applies_to_the_picked_text_with_undo() {
    let mut ed = editor();
    ed.push_mark(Mark::Text {
        pos: pos2(5.0, 5.0),
        text: "a".into(),
        color: Color32::RED,
        size: 20.0,
        style: TextStyle::Plain,
    });
    ed.picked = Some(0);
    ed.set_text_style(TextStyle::Box);
    assert!(matches!(
        ed.marks[0],
        Mark::Text {
            style: TextStyle::Box,
            ..
        }
    ));
    assert_eq!(ed.text_style, TextStyle::Box, "new text uses it too");
    ed.undo();
    assert!(matches!(
        ed.marks[0],
        Mark::Text {
            style: TextStyle::Plain,
            ..
        }
    ));
}

/// Clicking a preset in the open palette sets the colour (also on the picked
/// mark) and closes the palette.
#[test]
fn palette_preset_sets_the_color() {
    let ctx = ctx();
    let mut ed = editing_editor(&ctx);
    ed.push_mark(line(pos2(150.0, 150.0), pos2(250.0, 250.0)));
    ed.picked = Some(0);
    let presets: Vec<Color32> = PRESET_COLORS
        .iter()
        .map(|&(_, [r, g, b])| Color32::from_rgb(r, g, b))
        .collect();
    // Find a preset by clicking along the area under the toolbar.
    let mut hit = None;
    'scan: for y in (340..440).step_by(4) {
        for x in (0..800).step_by(4) {
            ed.palette_open = true;
            ed.color = Color32::from_rgb(1, 2, 3);
            drive(&mut ed, &ctx, vec![]);
            click_at(&mut ed, &ctx, pos2(x as f32, y as f32));
            if presets.contains(&ed.color) {
                hit = Some(ed.color);
                break 'scan;
            }
        }
    }
    let c = hit.expect("no click hit a preset in the palette");
    assert!(!ed.palette_open, "picking a preset closes the palette");
    assert!(
        matches!(ed.marks[0], Mark::Line { color, .. } if color == c),
        "picked mark recolored"
    );
}

/// A click outside the open palette only closes it: nothing gets drawn, and a
/// custom colour picked meanwhile joins the recent colours.
#[test]
fn click_outside_closes_the_palette_without_drawing() {
    let ctx = ctx();
    let mut ed = editing_editor(&ctx);
    ed.palette_open = true;
    ed.color = Color32::from_rgb(10, 20, 30); // as if picked with Custom
    drive(&mut ed, &ctx, vec![]);
    mouse_drag(&mut ed, &ctx, pos2(150.0, 130.0), pos2(250.0, 200.0));
    assert!(!ed.palette_open);
    assert!(ed.marks.is_empty(), "the closing click drew a mark");
    assert_eq!(ed.recent_colors, vec![Color32::from_rgb(10, 20, 30)]);

    // The next drag draws as usual.
    mouse_drag(&mut ed, &ctx, pos2(150.0, 130.0), pos2(250.0, 200.0));
    assert_eq!(ed.marks.len(), 1);
}

#[test]
fn recent_colors_are_newest_first_without_presets_or_repeats() {
    let mut ed = editor();
    for c in [
        (1, 1, 1),
        (2, 2, 2),
        (255, 40, 40),
        (1, 1, 1),
        (3, 3, 3),
        (4, 4, 4),
    ] {
        ed.color = Color32::from_rgb(c.0, c.1, c.2);
        ed.palette_open = true;
        ed.close_palette();
    }
    let rgb = |v| Color32::from_rgb(v, v, v);
    assert_eq!(ed.recent_colors, vec![rgb(4), rgb(3), rgb(1)]);
}

/// Clicking the toolbar's Area button switches the eraser to Area mode
/// (found by clicking along the bar under the selection).
#[test]
fn area_button_switches_the_eraser_mode() {
    use egui::{Event, PointerButton};
    let ctx = ctx();
    let mut ed = editor();
    drive(&mut ed, &ctx, vec![]);
    ed.selection = Some(Rect::from_min_max(pos2(100.0, 100.0), pos2(400.0, 300.0)));
    ed.editing = true;
    let click = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let mut hits = Vec::new();
    for y in (304..400).step_by(6) {
        for x in (0..800).step_by(6) {
            ed.tool = Tool::Eraser;
            ed.eraser_area = false;
            let p = pos2(x as f32, y as f32);
            drive(&mut ed, &ctx, vec![Event::PointerMoved(p)]);
            drive(&mut ed, &ctx, vec![click(p, true)]);
            drive(&mut ed, &ctx, vec![click(p, false)]);
            if ed.eraser_area {
                hits.push((x, y));
            }
            drive(&mut ed, &ctx, vec![Event::PointerGone]);
        }
    }
    assert!(
        !hits.is_empty(),
        "no click on the toolbar turned on Area mode"
    );
}

#[test]
fn area_eraser_works_with_a_real_mouse_drag() {
    let ctx = ctx();
    let mut ed = editor();
    drive(&mut ed, &ctx, vec![]); // first frame: texture, layout
                                  // On an 800×600 screen, away from the toolbars (which sit under it).
    ed.selection = Some(Rect::from_min_max(pos2(100.0, 100.0), pos2(400.0, 300.0)));
    ed.editing = true;
    ed.push_mark(line(pos2(120.0, 200.0), pos2(380.0, 200.0)));
    ed.tool = Tool::Eraser;
    ed.eraser_area = true;
    mouse_drag(&mut ed, &ctx, pos2(150.0, 150.0), pos2(250.0, 250.0));
    let kinds: Vec<&str> = ed
        .marks
        .iter()
        .map(|m| match m {
            Mark::EraseArea { .. } => "area",
            Mark::Erase { .. } => "brush",
            Mark::Line { .. } => "line",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["line", "area"], "selection now {:?}", ed.selection);
}

/// The daemon's "pin now" signal reaches an open editor exactly once.
/// Uses its own event: the real one is checked by the other editor tests
/// running in parallel (every frame), and by any Pixtack editor that's open.
#[cfg(windows)]
#[test]
fn pin_request_signal_is_seen_once() {
    let name = format!(r"Local\pixtack-test-pin-{}", std::process::id());
    let h = create_event(&name);
    assert!(h != 0);
    assert!(!event_fired(h));
    set_event(&name);
    assert!(event_fired(h));
    assert!(!event_fired(h), "auto-reset: one request, one pin");
}

#[test]
fn tool_state_round_trip() {
    for t in Tool::ALL {
        assert!(Tool::from_name(t.name()) == Some(t));
    }
    let mut ed = editor();
    ed.tool = Tool::Eraser;
    ed.color = Color32::from_rgb(1, 2, 3);
    ed.width = 7.5;
    ed.eraser_area = true;
    ed.marker_area = true;
    let st = ed.state();
    let mut other = editor();
    other.restore(&State::from_text(&st.to_text()).unwrap());
    assert!(other.tool == Tool::Eraser);
    assert_eq!(other.color, Color32::from_rgb(1, 2, 3));
    assert_eq!(other.width, 7.5);
    assert!(other.eraser_area);
    assert!(other.marker_area);
}

#[test]
fn the_marker_highlights_freehand_or_a_dragged_box() {
    let ctx = ctx();
    let mut ed = editing_editor(&ctx);
    ed.tool = Tool::Marker;
    ed.color = Color32::from_rgb(255, 220, 0);
    // Freehand: a translucent stroke along the mouse.
    mouse_drag(&mut ed, &ctx, pos2(120.0, 150.0), pos2(300.0, 170.0));
    let Some(Mark::Pen { points, color, .. }) = ed.marks.last() else {
        panic!("no freehand stroke")
    };
    assert!(points.len() > 2 && color.a() < 255);

    // Area: a translucent filled box over the dragged rectangle.
    ed.marker_area = true;
    mouse_drag(&mut ed, &ctx, pos2(150.0, 200.0), pos2(350.0, 230.0));
    let Some(
        m @ Mark::Rect {
            a,
            b,
            filled: true,
            ellipse: false,
            ..
        },
    ) = ed.marks.last().cloned()
    else {
        panic!("no highlight box")
    };
    assert!(is_highlight(&m));
    assert_eq!((a, b), (pos2(150.0, 200.0), pos2(350.0, 230.0)));

    // Recolored, it stays see-through; the Shape options leave it alone.
    let i = ed.marks.len() - 1;
    ed.pick(i);
    assert_eq!(ed.color.a(), 255, "the toolbar shows the solid colour");
    ed.color = Color32::from_rgb(0, 200, 80);
    ed.restyle_picked(10.0, false, true);
    assert!(is_highlight(&ed.marks[i]));
    ed.set_shape(true);
    ed.set_fill(false);
    assert!(matches!(
        ed.marks[i],
        Mark::Rect {
            filled: true,
            ellipse: false,
            ..
        }
    ));
}

#[test]
fn pin_key_from_the_settings_pins_in_the_editor() {
    use egui::{Event, Key, Modifiers};
    let ctx = ctx();
    let mut ed = editor();
    ed.settings.pin_hotkey = crate::settings::Hotkey::parse("Ctrl+Shift+P").unwrap();
    drive(&mut ed, &ctx, vec![]);
    ed.selection = Some(Rect::from_min_max(pos2(100.0, 100.0), pos2(400.0, 300.0)));
    ed.editing = true;
    let key = |key, mods: Modifiers| Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: mods,
    };
    drive(&mut ed, &ctx, vec![key(Key::F3, Modifiers::NONE)]);
    assert!(
        ed.outcome.lock().unwrap().is_none(),
        "F3 is no longer the pin key"
    );
    let ctrl_shift = Modifiers {
        ctrl: true,
        shift: true,
        command: true,
        ..Default::default()
    };
    // Like a real window: the held modifiers are part of the frame's input too.
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
        modifiers: ctrl_shift,
        events: vec![key(Key::P, ctrl_shift)],
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| ed.frame(ctx));
    assert!(matches!(*ed.outcome.lock().unwrap(), Some(Done::Pin(..))));
}

#[test]
fn eraser_draws_over_marks_instead_of_grabbing_them() {
    let ctx = ctx();
    let mut ed = editor();
    let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
    ed.selection = Some(sel);
    ed.push_mark(line(pos2(10.0, 10.0), pos2(110.0, 10.0)));
    ed.tool = Tool::Eraser;
    ed.drag = ed.begin_drag(&ctx, sel, pos2(60.0, 10.0));
    assert!(matches!(ed.drag, Drag::Draw));
    ed.continue_drag(pos2(80.0, 12.0), sel);
    ed.end_drag();
    assert_eq!(ed.marks.len(), 2);
    assert!(matches!(&ed.marks[1], Mark::Erase { points, .. } if points.len() == 2));
    assert!(
        matches!(ed.marks[0], Mark::Line { a, .. } if a == pos2(10.0, 10.0)),
        "not moved"
    );
    assert_eq!(ed.picked, None, "an eraser stroke isn't selected");
    assert!(!mark_hit(&ctx, &ed.marks[1], pos2(70.0, 11.0)));
}

#[test]
fn picked_box_resizes_from_its_grips_with_undo() {
    let ctx = ctx();
    let mut ed = editor();
    let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
    ed.selection = Some(sel);
    ed.push_mark(Mark::Rect {
        a: pos2(20.0, 20.0),
        b: pos2(60.0, 50.0),
        color: Color32::RED,
        width: 2.0,
        ellipse: false,
        filled: false,
    });
    let original = ed.marks.clone();

    // Not picked: no grips, pressing the corner moves the box instead.
    assert!(ed.mark_grip_at(pos2(60.0, 50.0)).is_none());
    ed.picked = Some(0);

    // Drag the bottom-right corner out.
    ed.drag = ed.begin_drag(&ctx, sel, pos2(60.0, 50.0));
    assert!(matches!(ed.drag, Drag::ResizeMark { index: 0, .. }));
    ed.continue_drag(pos2(90.0, 70.0), sel);
    ed.end_drag();
    let Mark::Rect { a, b, .. } = &ed.marks[0] else {
        panic!()
    };
    assert_eq!((*a, *b), (pos2(20.0, 20.0), pos2(90.0, 70.0)));

    // The left edge grip dragged past the right side flips the box.
    ed.drag = ed.begin_drag(&ctx, sel, pos2(20.0, 45.0));
    assert!(matches!(ed.drag, Drag::ResizeMark { .. }));
    ed.continue_drag(pos2(120.0, 45.0), sel);
    ed.end_drag();
    let Mark::Rect { a, b, .. } = &ed.marks[0] else {
        panic!()
    };
    assert_eq!((*a, *b), (pos2(90.0, 20.0), pos2(120.0, 70.0)));

    ed.undo();
    ed.undo();
    assert!(ed.marks == original, "undo restores the size");
}

#[test]
fn shift_on_a_corner_grip_keeps_the_box_square() {
    let ctx = ctx();
    let mut ed = editor();
    let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
    ed.selection = Some(sel);
    ed.push_mark(Mark::Rect {
        a: pos2(20.0, 20.0),
        b: pos2(60.0, 50.0),
        color: Color32::RED,
        width: 2.0,
        ellipse: true,
        filled: false,
    });
    ed.picked = Some(0);
    ed.shift_down = true;
    ed.drag = ed.begin_drag(&ctx, sel, pos2(60.0, 50.0));
    ed.continue_drag(pos2(100.0, 70.0), sel);
    ed.end_drag();
    let Mark::Rect { a, b, .. } = &ed.marks[0] else {
        panic!()
    };
    assert_eq!(
        (*a, *b),
        (pos2(20.0, 20.0), pos2(100.0, 100.0)),
        "a circle, kept inside"
    );
}

#[test]
fn ctrl_arrows_resize_the_picked_box_not_the_region() {
    let ctx = ctx();
    let mut ed = editing_editor(&ctx);
    let sel = ed.selection.unwrap();
    ed.push_mark(Mark::Rect {
        a: pos2(150.0, 150.0),
        b: pos2(200.0, 200.0),
        color: Color32::RED,
        width: 2.0,
        ellipse: false,
        filled: false,
    });
    ed.picked = Some(0);
    let key = |key, shift| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers {
            ctrl: true,
            command: true,
            shift,
            ..Default::default()
        },
    };
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
        modifiers: egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        },
        events: vec![key(Key::ArrowRight, false), key(Key::ArrowDown, false)],
        ..Default::default()
    };
    let _ = ctx.run(input, |ctx| ed.frame(ctx));
    let Mark::Rect { a, b, .. } = &ed.marks[0] else {
        panic!()
    };
    let s = 1.0 / ed.scale;
    assert_eq!((*a, *b), (pos2(150.0, 150.0), pos2(200.0 + s, 200.0 + s)));
    assert_eq!(ed.selection, Some(sel), "the region stays");
    ed.undo(); // both keys came in one frame: one undo step
    let Mark::Rect { b, .. } = &ed.marks[0] else {
        panic!()
    };
    assert_eq!(*b, pos2(200.0, 200.0));
}

#[test]
fn picked_line_ends_drag_and_keep_the_bend() {
    let ctx = ctx();
    let mut ed = editor();
    let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
    ed.selection = Some(sel);
    ed.push_mark(line(pos2(10.0, 50.0), pos2(110.0, 50.0)));
    if let Mark::Line { mid, .. } = &mut ed.marks[0] {
        *mid = pos2(60.0, 30.0); // bent 20 up
    }
    let original = ed.marks.clone();

    // Not picked: pressing an end moves the whole line.
    ed.drag = ed.begin_drag(&ctx, sel, pos2(110.0, 50.0));
    assert!(matches!(ed.drag, Drag::MoveMark { .. }));
    ed.end_drag();

    ed.picked = Some(0);
    ed.drag = ed.begin_drag(&ctx, sel, pos2(110.0, 50.0));
    assert!(matches!(
        ed.drag,
        Drag::LineEnd {
            index: 0,
            b_end: true
        }
    ));
    ed.continue_drag(pos2(150.0, 90.0), sel);
    ed.end_drag();
    let Mark::Line { a, b, mid, .. } = &ed.marks[0] else {
        panic!()
    };
    assert_eq!((*a, *b), (pos2(10.0, 50.0), pos2(150.0, 90.0)));
    assert_eq!(*mid, pos2(80.0, 50.0), "same offset from the new midpoint");

    // Shift: the end snaps to 45 degrees around the other end.
    ed.shift_down = true;
    ed.drag = ed.begin_drag(&ctx, sel, pos2(10.0, 50.0));
    assert!(matches!(ed.drag, Drag::LineEnd { b_end: false, .. }));
    ed.continue_drag(pos2(60.0, 88.0), sel);
    ed.end_drag();
    let Mark::Line { a, .. } = &ed.marks[0] else {
        panic!()
    };
    assert!((a.y - 90.0).abs() < 0.01, "horizontal from b: {a:?}");

    ed.undo();
    ed.undo();
    assert!(ed.marks == original, "undo restores both ends");
}

#[test]
fn dragging_a_text_corner_scales_it_and_keeps_the_opposite_corner() {
    let ctx = ctx();
    let mut ed = editor();
    drive(&mut ed, &ctx, vec![]); // fonts
    let sel = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0));
    ed.selection = Some(sel);
    ed.push_mark(Mark::Text {
        pos: pos2(100.0, 100.0),
        text: "Hello".into(),
        color: Color32::RED,
        size: 20.0,
        style: TextStyle::Box,
    });
    let original = ed.marks.clone();
    let bounds = |ed: &Editor| match &ed.marks[0] {
        Mark::Text {
            pos,
            text,
            size,
            style,
            ..
        } => text_bounds(&ctx, *pos, text, *size, *style),
        _ => panic!(),
    };
    let r = bounds(&ed);
    assert!(
        ed.text_grip_at(&ctx, r.right_bottom()).is_none(),
        "no grips until picked"
    );
    ed.picked = Some(0);

    // Bottom-right corner (its grip sits 4 points outside), dragged to double the size.
    let grip = r.right_bottom() + vec2(4.0, 4.0);
    ed.drag = ed.begin_drag(&ctx, sel, grip);
    assert!(matches!(ed.drag, Drag::ResizeText { index: 0, .. }));
    ed.continue_drag(r.min + r.size() * 2.0, sel);
    ed.end_drag();
    let Mark::Text { size, .. } = &ed.marks[0] else {
        panic!()
    };
    assert!((size - 40.0).abs() < 0.01, "size {size}");
    let big = bounds(&ed);
    assert!(
        big.min.distance(r.min) < 1.5,
        "top-left stays: {:?} vs {:?}",
        big.min,
        r.min
    );
    assert!(
        (ed.text_size() - 40.0).abs() < 0.01,
        "the toolbar shows the new size"
    );

    // Top-left corner dragged in: shrinks toward the bottom-right corner.
    ed.drag = ed.begin_drag(&ctx, sel, big.left_top() - vec2(4.0, 4.0));
    assert!(matches!(ed.drag, Drag::ResizeText { .. }));
    ed.continue_drag(big.min + big.size() * 0.5, sel);
    ed.end_drag();
    let Mark::Text { size, .. } = &ed.marks[0] else {
        panic!()
    };
    assert!((size - 20.0).abs() < 0.01, "size {size}");
    let small = bounds(&ed);
    assert!(small.max.distance(big.max) < 1.5, "bottom-right stays");

    ed.undo();
    ed.undo();
    assert!(ed.marks == original, "undo restores the size");
}

fn rect_at(x: f32, y: f32) -> Mark {
    Mark::Rect {
        a: pos2(x, y),
        b: pos2(x + 20.0, y + 20.0),
        color: Color32::RED,
        width: 2.0,
        ellipse: false,
        filled: false,
    }
}

#[test]
fn step_tool_clicks_drop_numbered_circles_that_export() {
    let ctx = ctx();
    let mut ed = editing_editor(&ctx);
    ed.tool = Tool::Step;
    ed.color = Color32::from_rgb(0, 0, 255);
    click_at(&mut ed, &ctx, pos2(150.0, 150.0));
    click_at(&mut ed, &ctx, pos2(250.0, 150.0));
    let numbers: Vec<u32> = ed
        .marks
        .iter()
        .map(|m| match m {
            Mark::Step { n, .. } => *n,
            _ => panic!("not a step"),
        })
        .collect();
    assert_eq!(numbers, [1, 2]);
    assert_eq!(ed.picked, Some(1), "the new step is picked");

    // Clicking a step picks it instead of adding one.
    click_at(&mut ed, &ctx, pos2(152.0, 150.0));
    assert_eq!((ed.marks.len(), ed.picked), (2, Some(0)));

    // Deleting step 1 doesn't reuse a number: the next one is 3.
    ed.delete_picked();
    click_at(&mut ed, &ctx, pos2(350.0, 250.0));
    assert!(matches!(ed.marks.last(), Some(Mark::Step { n: 3, .. })));

    // Exported: a blue disc with a white ring and a light number.
    let mut ed = editor();
    ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
    let blue = Color32::from_rgb(0, 0, 255);
    ed.push_mark(Mark::Step {
        pos: pos2(100.0, 50.0),
        n: 1,
        color: blue,
        size: 20.0,
    });
    let out = ed.render();
    assert_eq!(pixel(&out, 115, 50), [0, 0, 255, 255], "inside the disc");
    let ring = pixel(&out, 100, 69);
    assert!(ring[0] > 200 && ring[1] > 200, "white ring: {ring:?}");
    let digit = (44..57).any(|y| pixel(&out, 100, y)[0] > 150);
    assert!(digit, "the number is drawn in a light colour on blue");
}

#[test]
fn shift_click_and_shift_drag_pick_several_marks() {
    let ctx = ctx();
    let mut ed = editor();
    drive(&mut ed, &ctx, vec![]);
    let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
    ed.selection = Some(sel);
    for x in [10.0, 60.0, 110.0] {
        ed.push_mark(rect_at(x, 10.0));
    }
    ed.pick(0);
    ed.shift_down = true;
    ed.toggle_pick(2);
    assert_eq!(ed.picks(), [0, 2]);
    assert_eq!(
        ed.single_pick(),
        None,
        "no resize grips with several picked"
    );
    assert!(ed.mark_grip_at(pos2(30.0, 30.0)).is_none());
    ed.toggle_pick(0);
    assert_eq!(ed.picks(), [2], "Shift+click again takes it out");

    // Shift+drag a rectangle over the first two (touching is enough): added.
    ed.drag = ed.begin_drag(&ctx, sel, pos2(5.0, 60.0));
    assert!(matches!(ed.drag, Drag::PickArea { .. }));
    ed.continue_drag(pos2(65.0, 25.0), sel);
    ed.finish_pick_area(&ctx);
    ed.end_drag();
    assert_eq!(ed.picks(), [0, 1, 2]);

    // Without Shift, pressing empty space with the Move tool drops the picks.
    ed.shift_down = false;
    ed.drag = ed.begin_drag(&ctx, sel, pos2(100.0, 80.0));
    ed.end_drag();
    assert!(ed.picks().is_empty());
}

#[test]
fn several_picked_marks_move_recolor_and_delete_together() {
    let ctx = ctx();
    let mut ed = editor();
    let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
    ed.selection = Some(sel);
    for x in [10.0, 60.0, 110.0] {
        ed.push_mark(rect_at(x, 10.0));
    }
    ed.pick_all(vec![0, 2]);
    let original = ed.marks.clone();

    // Dragging one of them moves both picked ones; the middle stays.
    ed.drag = ed.begin_drag(&ctx, sel, pos2(10.0, 15.0));
    assert!(matches!(ed.drag, Drag::MoveMark { index: 0, .. }));
    ed.continue_drag(pos2(10.0, 45.0), sel);
    ed.end_drag();
    let top = |m: &Mark| match m {
        Mark::Rect { a, .. } => a.y,
        _ => panic!(),
    };
    assert_eq!(
        ed.marks.iter().map(top).collect::<Vec<_>>(),
        [40.0, 10.0, 40.0]
    );
    assert_eq!(ed.picks(), [0, 2], "still both picked");

    ed.color = Color32::GREEN;
    ed.restyle_picked(100.0, false, true);
    let colors: Vec<Color32> = ed
        .marks
        .iter()
        .map(|m| match m {
            Mark::Rect { color, .. } => *color,
            _ => panic!(),
        })
        .collect();
    assert_eq!(colors, [Color32::GREEN, Color32::RED, Color32::GREEN]);

    ed.delete_picked();
    assert_eq!(ed.marks.len(), 1);
    assert_eq!(top(&ed.marks[0]), 10.0, "the unpicked one is left");
    ed.undo();
    ed.undo();
    ed.undo();
    assert!(ed.marks == original, "undo brings back each step");
}

#[test]
fn ctrl_a_picks_all_and_ctrl_d_duplicates_them() {
    let ctx = ctx();
    let mut ed = editing_editor(&ctx);
    ed.push_mark(rect_at(150.0, 150.0));
    ed.push_mark(Mark::Step {
        pos: pos2(250.0, 200.0),
        n: 1,
        color: Color32::RED,
        size: 14.0,
    });
    ed.push_mark(Mark::Erase {
        points: vec![pos2(300.0, 200.0)],
        width: 8.0,
    });
    let ctrl = egui::Modifiers {
        ctrl: true,
        command: true,
        ..Default::default()
    };
    let press = |ed: &mut Editor, key| {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            modifiers: ctrl,
            events: vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: ctrl,
            }],
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| ed.frame(ctx));
    };
    press(&mut ed, Key::A);
    assert_eq!(ed.picks(), [0, 1], "everything but the eraser stroke");

    press(&mut ed, Key::D);
    assert_eq!(ed.marks.len(), 5);
    assert!(matches!(ed.marks[3], Mark::Rect { a, .. } if a == pos2(166.0, 166.0)));
    assert!(
        matches!(ed.marks[4], Mark::Step { n: 2, pos, .. } if pos == pos2(266.0, 216.0)),
        "a copied step gets the next number"
    );
    assert_eq!(ed.picks(), [3, 4], "the copies are picked, ready to move");
    ed.undo();
    assert_eq!(ed.marks.len(), 3, "one undo removes all copies");
}

#[test]
fn text_sizes_cover_13_to_200_and_round_trip() {
    assert_eq!(text_size_for(1.0), TEXT_MIN);
    assert_eq!(text_size_for(3.0), 19.0, "small sizes are as before");
    assert_eq!(text_size_for(TEXT_KNEE), 28.0);
    assert!((text_size_for(12.0) - TEXT_MAX).abs() < 0.01);
    let mut last = 0.0;
    for k in 0..=110 {
        let w = 1.0 + k as f32 * 0.1;
        let size = text_size_for(w);
        assert!(size > last, "grows steadily at {w}");
        assert!(
            (width_for_text(size) - w).abs() < 0.001,
            "round trip at {w}"
        );
        last = size;
    }
}

#[test]
fn esc_unpicks_first_then_cancels() {
    let ctx = ctx();
    let mut ed = editing_editor(&ctx);
    ed.push_mark(rect_at(150.0, 150.0));
    ed.pick(0);
    // Did this frame ask the window to close?
    let esc = |ed: &mut Editor| -> bool {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
            events: vec![egui::Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }],
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| ed.frame(ctx));
        out.viewport_output.values().any(|v| {
            v.commands
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::Close))
        })
    };
    assert!(!esc(&mut ed), "the first Esc doesn't close the editor");
    assert!(ed.picks().is_empty(), "it unpicks");
    assert_eq!(ed.marks.len(), 1, "and keeps the drawing");
    assert!(esc(&mut ed), "the second Esc cancels");
}

#[test]
fn move_delete_undo_redo() {
    let ctx = ctx();
    let mut ed = editor();
    let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
    ed.selection = Some(sel);
    ed.push_mark(line(pos2(10.0, 10.0), pos2(60.0, 10.0)));
    let original = ed.marks.clone();

    // Drag the line 20 points down (grabbed away from its middle bend dot).
    ed.drag = ed.begin_drag(&ctx, sel, pos2(15.0, 10.0));
    assert!(matches!(ed.drag, Drag::MoveMark { index: 0, .. }));
    ed.continue_drag(pos2(15.0, 20.0), sel);
    ed.continue_drag(pos2(15.0, 30.0), sel);
    ed.end_drag();
    let Mark::Line { a, b, .. } = &ed.marks[0] else {
        panic!()
    };
    assert_eq!((*a, *b), (pos2(10.0, 30.0), pos2(60.0, 30.0)));

    ed.undo();
    assert!(ed.marks == original, "undo restores the position");
    ed.redo();
    let Mark::Line { a, .. } = &ed.marks[0] else {
        panic!()
    };
    assert_eq!(*a, pos2(10.0, 30.0));

    // Pressing on a mark without moving it leaves no extra undo step.
    let steps = ed.history.len();
    ed.drag = ed.begin_drag(&ctx, sel, pos2(15.0, 30.0));
    assert!(matches!(ed.drag, Drag::MoveMark { .. }));
    ed.end_drag();
    assert_eq!(ed.history.len(), steps);

    // Delete the picked mark, then undo the delete.
    ed.picked = Some(0);
    ed.delete_picked();
    assert!(ed.marks.is_empty());
    ed.undo();
    assert_eq!(ed.marks.len(), 1);
}

#[test]
fn wheel_resizes_the_last_drawn_mark_in_one_undo_step() {
    let mut ed = editor();
    ed.width = 3.0;
    ed.current = Some(line(pos2(10.0, 10.0), pos2(90.0, 10.0)));
    ed.drag = Drag::Draw;
    ed.end_drag();
    assert_eq!(ed.picked, Some(0), "a new mark stays picked");
    let steps = ed.history.len();

    // Three wheel notches in quick succession.
    for (k, t) in [1.0, 1.1, 1.2].into_iter().enumerate() {
        ed.width = 4.0 + k as f32;
        ed.restyle_picked(t, true, false);
    }
    let Mark::Line { width, color, .. } = &ed.marks[0] else {
        panic!()
    };
    assert_eq!(
        (*width, *color),
        (6.0, Color32::RED),
        "size changed, colour kept"
    );
    assert_eq!(ed.history.len(), steps + 1, "one undo step for the burst");
    ed.undo();
    let Mark::Line { width, .. } = &ed.marks[0] else {
        panic!()
    };
    assert_eq!(*width, 3.0);
}

#[test]
fn picking_loads_the_marks_style() {
    let mut ed = editor();
    ed.push_mark(Mark::Pen {
        points: vec![pos2(0.0, 0.0), pos2(10.0, 10.0)],
        color: Color32::from_rgba_unmultiplied(0, 200, 0, 100), // marker
        width: 20.0,
    });
    ed.width = 1.0;
    ed.pick(0);
    assert_eq!(ed.width, 5.0);
    assert_eq!(ed.color, Color32::from_rgb(0, 200, 0));
    // Recolouring a marker keeps it translucent.
    ed.color = Color32::from_rgb(0, 0, 255);
    ed.restyle_picked(5.0, false, true);
    let Mark::Pen { color, width, .. } = &ed.marks[0] else {
        panic!()
    };
    assert_eq!(
        (*color, *width),
        (Color32::from_rgba_unmultiplied(0, 0, 255, 100), 20.0)
    );
}

/// Timing check: `cargo test --release --bin pixtack rebuild_speed -- --ignored --nocapture`
#[test]
#[ignore]
fn rebuild_speed() {
    let ctx = ctx();
    let shot = Shot {
        width: 1920,
        height: 1080,
        rgba: vec![128; 1920 * 1080 * 4],
    };
    let mut ed = Editor::new(shot, Vec::new(), Arc::new(Mutex::new(None)));
    ed.scale = 1.25;
    ed.marks.push(Mark::Effect {
        a: pos2(100.0, 100.0),
        b: pos2(600.0, 500.0),
        kind: Effect::Blur,
        strength: 12.0,
    });
    ed.marks.push(Mark::Effect {
        a: pos2(700.0, 100.0),
        b: pos2(1200.0, 500.0),
        kind: Effect::Mosaic,
        strength: 14.0,
    });
    ed.rebuild_effects(&ctx);
    let t = std::time::Instant::now();
    for _ in 0..20 {
        ed.rebuild_effects(&ctx);
    }
    println!(
        "rebuild: {:.1} ms each",
        t.elapsed().as_secs_f64() * 1000.0 / 20.0
    );
    let ms = |f: &mut dyn FnMut()| {
        let t = std::time::Instant::now();
        for _ in 0..20 {
            f();
        }
        t.elapsed().as_secs_f64() * 1000.0 / 20.0
    };
    let mut img = ed.original.clone();
    println!("clone: {:.1} ms", ms(&mut || img = ed.original.clone()));
    println!(
        "blur 625x500 r15: {:.1} ms",
        ms(&mut || raster::blur(&mut img, 125, 125, 750, 625, 15))
    );
    println!(
        "mosaic 625x500: {:.1} ms",
        ms(&mut || raster::pixelate(&mut img, 875, 125, 1500, 625, 18))
    );
    println!(
        "to ColorImage: {:.1} ms",
        ms(&mut || {
            let _ = egui::ColorImage::from_rgba_unmultiplied([1920, 1080], &img.rgba);
        })
    );
}

#[test]
fn reediting_text_is_one_undo_step() {
    let mut ed = editor();
    ed.push_mark(Mark::Text {
        pos: pos2(5.0, 5.0),
        text: "old".into(),
        color: Color32::BLUE,
        size: 22.0,
        style: TextStyle::Plain,
    });
    ed.reedit_text(0);
    assert!(ed.marks.is_empty());
    assert_eq!(ed.color, Color32::BLUE);
    assert!((ed.text_size() - 22.0).abs() < 0.01, "same size as before");
    ed.typing.as_mut().unwrap().text = "new".into();
    ed.commit_text();
    let Mark::Text { text, .. } = &ed.marks[0] else {
        panic!()
    };
    assert_eq!(text, "new");
    ed.undo();
    let Mark::Text { text, .. } = &ed.marks[0] else {
        panic!()
    };
    assert_eq!(text, "old");
}

/// Bounding box (x0, y0, x1, y1, inclusive) of the pixels in `area` that `ink` picks.
fn ink_box(
    shot: &Shot,
    area: (u32, u32, u32, u32),
    ink: impl Fn([u8; 4]) -> bool,
) -> Option<(u32, u32, u32, u32)> {
    let (ax0, ay0, ax1, ay1) = area;
    let mut b: Option<(u32, u32, u32, u32)> = None;
    for y in ay0..ay1 {
        for x in ax0..ax1 {
            if ink(pixel(shot, x, y)) {
                b = Some(match b {
                    None => (x, y, x, y),
                    Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                });
            }
        }
    }
    b
}

#[test]
fn resized_text_exports_at_the_size_shown_on_screen() {
    let ctx = ctx();
    let mut ed = editor();
    let sel = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0));
    ed.selection = Some(sel);
    let text = |size| Mark::Text {
        pos: pos2(10.0, 10.0),
        text: "Hello".into(),
        color: Color32::from_rgb(255, 0, 0),
        size,
        style: TextStyle::Plain,
    };
    ed.push_mark(text(20.0));
    let red = |p: [u8; 4]| p[0] > 150 && p[1] < 120;
    let small = ink_box(&ed.render(), (0, 0, 200, 100), red).expect("text exported");

    // Double it by dragging its bottom-right grip, like a user would.
    ed.pick(0);
    let r = text_bounds(&ctx, pos2(10.0, 10.0), "Hello", 20.0, TextStyle::Plain);
    ed.drag = ed.begin_drag(&ctx, sel, r.right_bottom() + vec2(4.0, 4.0));
    ed.continue_drag(r.min + r.size() * 2.0, sel);
    ed.end_drag();
    let Mark::Text { size, .. } = ed.marks[0] else {
        panic!()
    };
    assert!((size - 40.0).abs() < 0.01);

    // The exported letters sit inside the box egui shows on screen, and fill most of it.
    let (x0, y0, x1, y1) = ink_box(&ed.render(), (0, 0, 200, 100), red).expect("text exported");
    let shown = text_rect(&ctx, pos2(10.0, 10.0), "Hello", 40.0).expand(2.0);
    for (x, y) in [(x0, y0), (x1, y1)] {
        assert!(
            shown.contains(pos2(x as f32, y as f32)),
            "ink at ({x}, {y}) outside {shown:?}"
        );
    }
    let ink_w = (x1 - x0 + 1) as f32;
    assert!(
        ink_w > shown.width() * 0.8,
        "ink {ink_w} wide, box {}",
        shown.width()
    );

    // And it really is twice the size.
    let ratio = ink_w / (small.2 - small.0 + 1) as f32;
    assert!(
        (1.85..=2.15).contains(&ratio),
        "40 pt is {ratio}× as wide as 20 pt"
    );
}

#[test]
fn a_step_number_is_centered_in_its_circle_when_exported() {
    let mut ed = editor();
    ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(200.0, 100.0)));
    for n in [1, 4, 8, 12] {
        ed.marks.clear();
        let dark = Color32::from_rgb(0, 0, 160);
        ed.push_mark(Mark::Step {
            pos: pos2(100.0, 50.0),
            n,
            color: dark,
            size: 30.0,
        });
        let out = ed.render();
        // Light pixels well inside the disc (the white ring is at the edge).
        let digit = |x: u32, y: u32| {
            let d = pos2(x as f32 + 0.5, y as f32 + 0.5).distance(pos2(100.0, 50.0));
            d < 24.0 && pixel(&out, x, y)[0] > 160
        };
        let mut b: Option<(u32, u32, u32, u32)> = None;
        for y in 20..80 {
            for x in 70..130 {
                if digit(x, y) {
                    b = Some(match b {
                        None => (x, y, x, y),
                        Some((x0, y0, x1, y1)) => (x0.min(x), y0.min(y), x1.max(x), y1.max(y)),
                    });
                }
            }
        }
        let (x0, y0, x1, y1) = b.unwrap_or_else(|| panic!("number {n} drawn"));
        let cx = (x0 + x1 + 1) as f32 / 2.0;
        let cy = (y0 + y1 + 1) as f32 / 2.0;
        assert!((cx - 100.0).abs() <= 2.0, "{n}: centre x {cx}");
        assert!((cy - 50.0).abs() <= 2.0, "{n}: centre y {cy}");
    }
}

#[test]
fn duplicating_a_mosaic_pixelates_the_copy_too() {
    let ctx = ctx();
    let mut ed = checker_editor();
    ed.push_mark(Mark::Effect {
        a: pos2(20.0, 20.0),
        b: pos2(60.0, 50.0),
        kind: Effect::Mosaic,
        strength: 10.0,
    });
    ed.rebuild_effects(&ctx);
    ed.pick(0);
    ed.duplicate_picked();
    assert!(ed.effects_dirty, "the copy needs the pixels rebuilt");
    ed.rebuild_effects(&ctx);

    let Mark::Effect { a, b, .. } = ed.marks[1] else {
        panic!("the copy is a mosaic")
    };
    assert_eq!((a, b), (pos2(36.0, 36.0), pos2(76.0, 66.0)));
    let (orig, shot) = (&ed.original, ed.shot());
    let same = |x0: u32, x1: u32, y0: u32, y1: u32| {
        (y0..y1).all(|y| (x0..x1).all(|x| pixel(shot, x, y) == pixel(orig, x, y)))
    };
    assert!(
        !same(62, 76, 52, 66),
        "the part only the copy covers is pixelated"
    );
    assert!(same(100, 200, 0, 100), "nothing else changed");
}

/// Tool: the README's demo frames. Marks a screenshot up step by step through the real
/// export code and saves each step as `frame_N.png`. Run with
/// `PIXTACK_DEMO_BG=<screenshot.png> PIXTACK_DEMO_OUT=<folder> cargo test --bin pixtack write_readme_demo -- --ignored`
#[test]
#[ignore]
fn write_readme_demo() {
    let bg = std::env::var("PIXTACK_DEMO_BG").expect("set PIXTACK_DEMO_BG to a PNG");
    let out =
        std::path::PathBuf::from(std::env::var("PIXTACK_DEMO_OUT").expect("set PIXTACK_DEMO_OUT"));
    let ctx = ctx();
    let shot = output::load_png(std::path::Path::new(&bg)).unwrap();
    let (w, h) = (shot.width as f32, shot.height as f32);
    let mut ed = Editor::new(shot, Vec::new(), Arc::new(Mutex::new(None)));
    ed.selection = Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h)));

    let red = Color32::from_rgb(235, 45, 45);
    let text = |pos, s: &str, style| Mark::Text {
        pos,
        text: s.into(),
        color: red,
        size: 22.0,
        style,
    };
    let step = |pos, n| Mark::Step {
        pos,
        n,
        color: red,
        size: step_radius(5.0),
    };
    // Each inner list is one frame's new marks.
    let frames: Vec<Vec<Mark>> = vec![
        vec![],
        vec![Mark::Effect {
            a: pos2(278.0, 274.0),
            b: pos2(560.0, 306.0),
            kind: Effect::Blur,
            strength: effect_strength(Effect::Blur, 8.0),
        }],
        vec![
            text(pos2(742.0, 232.0), "Private, blurred", TextStyle::Plain),
            Mark::Line {
                a: pos2(760.0, 266.0),
                b: pos2(708.0, 288.0),
                mid: pos2(728.0, 272.0),
                arrow: true,
                color: red,
                width: 4.0,
            },
        ],
        vec![Mark::Rect {
            a: pos2(626.0, 412.0),
            b: pos2(706.0, 464.0),
            color: red,
            width: 4.0,
            ellipse: false,
            filled: false,
        }],
        vec![
            step(pos2(744.0, 438.0), 1),
            text(pos2(772.0, 424.0), "Turn on 2FA", TextStyle::Plain),
        ],
        vec![
            Mark::Rect {
                a: pos2(742.0, 482.0),
                b: pos2(954.0, 556.0),
                color: red,
                width: 4.0,
                ellipse: true,
                filled: false,
            },
            step(pos2(976.0, 519.0), 2),
        ],
    ];
    std::fs::create_dir_all(&out).unwrap();
    for (i, marks) in frames.into_iter().enumerate() {
        for m in marks {
            ed.push_mark(m);
        }
        ed.rebuild_effects(&ctx);
        output::save_png(&ed.render(), &out.join(format!("frame_{i}.png"))).unwrap();
    }
}

#[test]
fn read_qr_copies_what_the_code_says_and_closes() {
    let ctx = ctx();
    let (w, h) = (300u32, 240u32);
    let mut rgba = vec![255u8; (w * h * 4) as usize];
    let code = qrcode::QrCode::new(b"WIFI:S:Office;T:WPA;P:secret;;").unwrap();
    let n = code.width() as u32;
    for (k, c) in code.to_colors().iter().enumerate() {
        if *c == qrcode::Color::Dark {
            let (cx, cy) = (k as u32 % n, k as u32 / n);
            for d in 0..16 {
                let (px, py) = (60 + cx * 4 + d % 4, 40 + cy * 4 + d / 4);
                let i = ((py * w + px) * 4) as usize;
                rgba[i..i + 3].copy_from_slice(&[0, 0, 0]);
            }
        }
    }
    let outcome = Arc::new(Mutex::new(None));
    let mut ed = Editor::new(
        Shot {
            width: w,
            height: h,
            rgba,
        },
        Vec::new(),
        outcome.clone(),
    );
    drive(&mut ed, &ctx, vec![]);
    let full = Rect::from_min_size(ed.origin, vec2(w as f32, h as f32) / ed.scale);
    ed.selection = Some(full);
    ed.editing = true;
    ed.read_qr(&ctx);
    assert!(ed.close_at.is_some());
    let Some(Done::Text(text)) = outcome.lock().unwrap().take() else {
        panic!("nothing copied")
    };
    assert_eq!(text, "WIFI:S:Office;T:WPA;P:secret;;");

    // A selection without a code says so and stays open.
    let mut ed = editing_editor(&ctx);
    ed.read_qr(&ctx);
    assert!(ed.close_at.is_none());
    assert_eq!(ed.notice.as_ref().unwrap().0, "No QR code found");
}

#[test]
fn a_zoom_bubble_shows_the_spot_twice_as_big() {
    let ctx = ctx();
    // A white screen with one 4 × 4 red square at (100, 60).
    let (w, h) = (300u32, 200u32);
    let mut rgba = vec![255u8; (w * h * 4) as usize];
    for y in 60..64 {
        for x in 100..104 {
            let i = ((y * w + x) * 4) as usize;
            rgba[i..i + 3].copy_from_slice(&[255, 0, 0]);
        }
    }
    let mut ed = Editor::new(
        Shot {
            width: w,
            height: h,
            rgba,
        },
        Vec::new(),
        Arc::new(Mutex::new(None)),
    );
    drive(&mut ed, &ctx, vec![]);
    let to_pt = |x: f32, y: f32| ed.origin + vec2(x, y) / ed.scale;
    ed.selection = Some(Rect::from_min_max(
        to_pt(0.0, 0.0),
        to_pt(w as f32, h as f32),
    ));
    ed.editing = true;
    ed.tool = Tool::Magnify;
    ed.width = 2.0;

    // A click on the square: the lens goes up-right, or wherever it fits.
    let spot = to_pt(102.0, 62.0);
    let mut m = ed.new_mark(spot).unwrap();
    ed.place_bubble(&mut m);
    let Mark::Magnify {
        src, pos, radius, ..
    } = m
    else {
        panic!()
    };
    assert_eq!(src, spot);
    assert!(pos.distance(src) > radius, "the lens sits beside the spot");
    assert!(
        ed.selection.unwrap().shrink(radius).contains(pos),
        "and inside the selection"
    );
    ed.push_mark(m);

    // Exported: the lens centre shows the red square, 2x bigger (8 px across).
    let out = ed.render();
    let px = |p: Pos2| {
        (
            (p.x - ed.origin.x) * ed.scale,
            (p.y - ed.origin.y) * ed.scale,
        )
    };
    let (cx, cy) = px(pos);
    let (cx, cy) = (cx as u32, cy as u32);
    assert_eq!(pixel(&out, cx, cy), [255, 0, 0, 255]);
    assert_eq!(
        pixel(&out, cx + 3, cy),
        [255, 0, 0, 255],
        "2x: 4 px of red each way"
    );
    assert_eq!(pixel(&out, cx + 6, cy), [255, 255, 255, 255]);
    // The size setting changes the lens.
    ed.pick(0);
    ed.width = 8.0;
    ed.restyle_picked(5.0, true, false);
    assert!(matches!(ed.marks[0], Mark::Magnify { radius, .. } if radius == magnify_radius(8.0)));
}

#[test]
fn cropping_by_dragging_the_selection_can_be_undone() {
    let ctx = ctx();
    let mut ed = editing_editor(&ctx);
    let before = ed.selection.unwrap();
    // Drag the bottom-right corner in: crop.
    ed.drag = ed.begin_drag(&ctx, before, before.right_bottom());
    assert!(matches!(ed.drag, Drag::Resize(_)));
    ed.continue_drag(pos2(300.0, 220.0), ctx.screen_rect());
    ed.end_drag();
    let cropped = ed.selection.unwrap();
    assert_eq!(cropped.max, pos2(300.0, 220.0));
    ed.undo();
    assert_eq!(ed.selection, Some(before), "undo brings the crop back");
    ed.redo();
    assert_eq!(ed.selection, Some(cropped));
    // Grabbing a corner without moving it adds no undo step.
    let steps = ed.history.len();
    ed.drag = ed.begin_drag(&ctx, cropped, cropped.right_bottom());
    ed.end_drag();
    assert_eq!(ed.history.len(), steps);
}
