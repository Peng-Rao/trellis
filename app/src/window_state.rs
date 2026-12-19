//! The main window opens where, and as big as, it was last left.

use rune::WindowPlacement;
use trellis_core::settings::WindowState;

pub const DEFAULT_SIZE: (f32, f32) = (1280., 800.);
pub const MIN_SIZE: (f32, f32) = (820., 480.);

/// The window's place, to save.
pub fn capture(p: &WindowPlacement) -> WindowState {
    let scale = if p.scale > 0.0 { p.scale } else { 1.0 };
    let (x, y, w, h) = match p.restore {
        // Maximized: remember the frame it goes back to.
        Some(((x, y), (w, h))) => (x, y, w, h),
        None => (
            p.position.0,
            p.position.1,
            p.content_size.0,
            p.content_size.1,
        ),
    };
    WindowState {
        x: (f64::from(x) / scale) as f32,
        y: (f64::from(y) / scale) as f32,
        width: (f64::from(w) / scale) as f32,
        height: (f64::from(h) / scale) as f32,
        maximized: p.maximized,
        fullscreen: p.full_screen,
        display: None,
        scale: Some(scale),
    }
}

/// Where to open the window, if a place was saved. Rune moves a window
/// that would open off every display back onto one.
pub fn restore(saved: Option<&WindowState>) -> Option<WindowPlacement> {
    let s = saved?;
    let scale = s.scale.filter(|v| v.is_finite() && *v > 0.0)?;
    if !(s.width.is_finite() && s.height.is_finite() && s.x.is_finite() && s.y.is_finite()) {
        return None;
    }
    let px = |v: f32| (f64::from(v) * scale).round();
    let w = s.width.max(MIN_SIZE.0);
    let h = s.height.max(MIN_SIZE.1);
    let position = (px(s.x) as i32, px(s.y) as i32);
    let content_size = (px(w) as u32, px(h) as u32);
    Some(WindowPlacement {
        position,
        content_position: position,
        content_size,
        scale,
        maximized: s.maximized,
        minimized: false,
        full_screen: s.fullscreen,
        restore: None,
        display: None,
        work_area: None,
    })
}
