//! The main window opens where, and as big as, it was last left.

use gpui::{App, Bounds, DisplayId, Window, WindowBounds, point, px, size};
use trellis_core::settings::WindowState;

pub const DEFAULT_SIZE: (f32, f32) = (1280., 800.);
pub const MIN_SIZE: (f32, f32) = (820., 480.);

/// The window's place now, to save.
pub fn capture(window: &Window, cx: &App) -> WindowState {
    let (bounds, maximized, fullscreen) = match window.window_bounds() {
        WindowBounds::Windowed(b) => (b, false, false),
        WindowBounds::Maximized(b) => (b, true, false),
        WindowBounds::Fullscreen(b) => (b, false, true),
    };
    WindowState {
        x: bounds.origin.x.as_f32(),
        y: bounds.origin.y.as_f32(),
        width: bounds.size.width.as_f32(),
        height: bounds.size.height.as_f32(),
        maximized,
        fullscreen,
        display: window
            .display(cx)
            .and_then(|d| d.uuid().ok())
            .map(|u| u.to_string()),
    }
}

/// Where to open the window: as saved and wholly on screen, centred on the
/// main display if its display is gone, or centred at the default size.
pub fn restore(saved: Option<&WindowState>, cx: &App) -> (WindowBounds, Option<DisplayId>) {
    let centred = || {
        let (w, h) = DEFAULT_SIZE;
        (
            WindowBounds::Windowed(Bounds::centered(None, size(px(w), px(h)), cx)),
            None,
        )
    };
    let Some(s) = saved else {
        return centred();
    };
    if !(s.width.is_finite() && s.height.is_finite() && s.x.is_finite() && s.y.is_finite()) {
        return centred();
    }
    let same = s.display.as_ref().and_then(|uuid| {
        cx.displays()
            .into_iter()
            .find(|d| d.uuid().ok().is_some_and(|u| u.to_string() == *uuid))
    });
    let Some(display) = same.clone().or_else(|| cx.primary_display()) else {
        return centred();
    };
    let area = display.bounds().size;
    let (area_w, area_h) = (area.width.as_f32(), area.height.as_f32());
    let width = s.width.clamp(MIN_SIZE.0, area_w.max(MIN_SIZE.0));
    let height = s.height.clamp(MIN_SIZE.1, area_h.max(MIN_SIZE.1));
    let bounds = if same.is_some() {
        // Wholly on screen, in case the display got smaller.
        let x = s.x.clamp(0., (area_w - width).max(0.));
        let y = s.y.clamp(0., (area_h - height).max(0.));
        Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
    } else {
        // Its display is gone: the saved size, centred on the main display.
        Bounds::centered(Some(display.id()), size(px(width), px(height)), cx)
    };
    let bounds = if s.fullscreen {
        WindowBounds::Fullscreen(bounds)
    } else if s.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    (bounds, Some(display.id()))
}
