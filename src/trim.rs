//! Give unused memory back to Windows while a window sits idle.
//!
//! Every Pixtack window opens its own OpenGL context, and on some graphics drivers
//! that alone keeps ~120 MB of RAM in use, even for a tiny pin. Most of it is only
//! touched at start-up, so once a pin (or Settings) hasn't been used for a moment we
//! ask Windows to page it out. The next mouse move brings back only what's needed.

use eframe::egui;

/// How long without input before trimming.
const IDLE_SECS: f64 = 2.0;

#[derive(Default)]
pub struct IdleTrim {
    /// When the window last had input (egui time, in seconds).
    last_input: f64,
    /// Trimmed since that input.
    done: bool,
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
        let idle = now - self.last_input;
        if idle >= IDLE_SECS {
            self.done = true;
            trim();
        } else {
            // egui only runs a frame on input, so ask for the one that trims.
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(IDLE_SECS - idle));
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
        let input = egui::RawInput { time: Some(time), events, ..Default::default() };
        let _ = ctx.run(input, |ctx| trim.frame(ctx));
    }

    #[test]
    fn trims_once_after_two_idle_seconds_and_again_after_new_input() {
        let ctx = egui::Context::default();
        let mut t = IdleTrim::default();
        frame(&mut t, &ctx, 0.0, vec![]);
        frame(&mut t, &ctx, 1.0, vec![]);
        assert!(!t.done, "not yet idle long enough");
        frame(&mut t, &ctx, 2.1, vec![]);
        assert!(t.done);
        let moved = egui::Event::PointerMoved(egui::pos2(5.0, 5.0));
        frame(&mut t, &ctx, 3.0, vec![moved]);
        assert!(!t.done, "input wakes it up");
        frame(&mut t, &ctx, 5.1, vec![]);
        assert!(t.done);
    }
}
