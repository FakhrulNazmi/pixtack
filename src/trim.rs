//! Give unused memory back to Windows while a window sits idle.
//!
//! Every Pixtack window opens its own OpenGL context, and on some graphics drivers
//! that alone keeps ~120 MB of RAM in use, even for a tiny pin. Most of it is only
//! touched at start-up, so once a pin (or Settings) hasn't been used for a moment we
//! ask Windows to page it out. The next mouse move brings back only what's needed.

use eframe::egui;

/// How long without input before trimming.
const IDLE_SECS: f64 = 2.0;
/// The first trim comes sooner: the driver's start-up memory is never needed again,
/// so it only has to wait until the window has drawn itself.
const FIRST_SECS: f64 = 0.3;

#[derive(Default)]
pub struct IdleTrim {
    /// When the window last had input (egui time, in seconds).
    last_input: f64,
    /// Trimmed since that input.
    done: bool,
    /// Trimmed at least once.
    trimmed_once: bool,
}

impl IdleTrim {
    /// Call once per frame.
    pub fn frame(&mut self, ctx: &egui::Context) {
        let (now, input) = ctx.input(|i| (i.time, !i.events.is_empty() || i.pointer.is_moving()));
        if input {
            self.last_input = now;
            self.done = false;
        }
        if self.done {
            return;
        }
        let wait = if self.trimmed_once {
            IDLE_SECS
        } else {
            FIRST_SECS
        };
        let idle = now - self.last_input;
        if idle >= wait {
            self.done = true;
            self.trimmed_once = true;
            trim();
        } else {
            // egui only runs a frame on input, so ask for the one that trims.
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait - idle));
        }
    }
}

/// Page out this process's working set (memory stays reserved, just not in RAM).
fn trim() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
        SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(trim: &mut IdleTrim, ctx: &egui::Context, time: f64, events: Vec<egui::Event>) {
        let input = egui::RawInput {
            time: Some(time),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| trim.frame(ctx));
    }

    #[test]
    fn trims_right_after_opening_then_after_two_idle_seconds() {
        let ctx = egui::Context::default();
        let mut t = IdleTrim::default();
        frame(&mut t, &ctx, 0.0, vec![]);
        assert!(!t.done);
        frame(&mut t, &ctx, 0.4, vec![]);
        assert!(t.done, "the first trim comes right after opening");
        let moved = egui::Event::PointerMoved(egui::pos2(5.0, 5.0));
        frame(&mut t, &ctx, 3.0, vec![moved]);
        assert!(!t.done, "input wakes it up");
        frame(&mut t, &ctx, 4.0, vec![]);
        assert!(!t.done, "later trims wait for two idle seconds");
        frame(&mut t, &ctx, 5.1, vec![]);
        assert!(t.done);
    }
}
