//! Trellis's palette, on top of gpui-component's theme.

use gpui::{App, Global, Hsla, Rgba, Window, WindowAppearance, rgb, rgba};
use gpui_component::{Theme, ThemeMode};
use trellis_core::settings::{Appearance, DEFAULT_FONT_SIZE, General};

/// Express design dimensions relative to the window's current base font.
pub fn scaled(design_px: f32) -> gpui::Rems {
    gpui::rems(design_px / f32::from(DEFAULT_FONT_SIZE))
}

#[cfg(target_os = "macos")]
pub const SERIF: &str = ".New York";
#[cfg(target_os = "macos")]
pub const MONO: &str = ".SF NS Mono";
#[cfg(target_os = "windows")]
pub const SERIF: &str = "Georgia";
#[cfg(target_os = "windows")]
pub const MONO: &str = "Consolas";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const SERIF: &str = "DejaVu Serif";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const MONO: &str = "DejaVu Sans Mono";

/// New York and SF Mono ship with macOS but are hidden from font listings,
/// so they are loaded from their files. Nothing is bundled. Other platforms
/// use fonts the system lists.
pub fn load_system_fonts(cx: &mut App) {
    if !cfg!(target_os = "macos") {
        return;
    }
    let fonts: Vec<std::borrow::Cow<'static, [u8]>> = [
        "/System/Library/Fonts/NewYork.ttf",
        "/System/Library/Fonts/NewYorkItalic.ttf",
        "/System/Library/Fonts/SFNSMono.ttf",
    ]
    .iter()
    .filter_map(|p| std::fs::read(p).ok())
    .map(std::borrow::Cow::Owned)
    .collect();
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        tracing::warn!("system fonts unavailable: {e}");
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,
    pub window: Hsla,
    pub sidebar: Hsla,
    pub sidebar_item_active: Hsla,
    pub content: Hsla,
    pub inspector: Hsla,
    pub text: Hsla,
    pub text_secondary: Hsla,
    pub text_tertiary: Hsla,
    pub separator: Hsla,
    pub accent: Hsla,
    pub accent_text: Hsla,
    pub selection: Hsla,
    pub on_selection: Hsla,
    pub hover: Hsla,
    pub star: Hsla,
    pub chip: Hsla,
    pub capsule: Hsla,
    pub drop: Hsla,
}

impl Global for Palette {}

fn c(v: u32) -> Hsla {
    Hsla::from(rgb(v))
}

fn ca(v: u32) -> Hsla {
    let r: Rgba = rgba(v);
    Hsla::from(r)
}

impl Palette {
    pub fn light() -> Self {
        Self {
            dark: false,
            window: c(0xFFFFFF),
            sidebar: c(0xF3F3F2),
            sidebar_item_active: ca(0x0A64E11F),
            content: c(0xFFFFFF),
            inspector: c(0xFAFAF9),
            text: c(0x1D1D1F),
            text_secondary: c(0x6E6E73),
            text_tertiary: c(0xA1A1A6),
            separator: ca(0x0000001A),
            accent: c(0x0A64E1),
            accent_text: c(0x1A66D9),
            selection: c(0x0A64E1),
            on_selection: c(0xFFFFFF),
            hover: ca(0x0000000A),
            star: c(0xF5880A),
            chip: ca(0x0000000D),
            capsule: ca(0xFFFFFFE6),
            drop: ca(0x0A64E133),
        }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            window: c(0x1E1E1E),
            sidebar: c(0x262626),
            sidebar_item_active: ca(0x3B82F633),
            content: c(0x1E1E1E),
            inspector: c(0x232323),
            text: c(0xEBEBF0),
            text_secondary: c(0x9E9EA3),
            text_tertiary: c(0x6B6B70),
            separator: ca(0xFFFFFF1A),
            accent: c(0x3B82F6),
            accent_text: c(0x6AA4FF),
            selection: c(0x2563EB),
            on_selection: c(0xFFFFFF),
            hover: ca(0xFFFFFF0D),
            star: c(0xF59E0B),
            chip: ca(0xFFFFFF14),
            capsule: ca(0x2C2C2EE6),
            drop: ca(0x3B82F640),
        }
    }
}

/// Re-applies the user's appearance, e.g. after the system switched light/dark.
pub fn reapply(window: &mut Window, cx: &mut App) {
    let library = crate::library::Library::global(cx);
    let general = library.read(cx).store.settings.general.clone();
    apply(&general, Some(window), cx);
}

pub fn palette(cx: &App) -> Palette {
    *cx.global::<Palette>()
}

fn is_dark(appearance: Appearance, system: WindowAppearance) -> bool {
    match appearance {
        Appearance::Light => false,
        Appearance::Dark => true,
        Appearance::System => matches!(
            system,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ),
    }
}

/// Applies the appearance to both Trellis's palette and the component theme.
pub fn apply(general: &General, window: Option<&mut Window>, cx: &mut App) {
    let dark = is_dark(general.appearance, cx.window_appearance());
    let p = if dark {
        Palette::dark()
    } else {
        Palette::light()
    };
    cx.set_global(p);
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        window,
        cx,
    );
    let theme = Theme::global_mut(cx);
    theme.font_size = gpui::px(f32::from(general.font_size));
    theme.shadow = true;
    // Components read either the resolved colors or the tokens, so both are set.
    macro_rules! set {
        ($($field:ident = $value:expr),+ $(,)?) => {
            $(
                theme.colors.$field = $value;
                theme.tokens.$field = $value.into();
            )+
        };
    }
    set!(
        accent = p.hover,
        primary = p.accent,
        ring = p.accent,
        background = p.window,
        table = p.content,
        table_head = p.content,
        table_even = p.content,
        table_active = p.selection,
        table_active_border = gpui::transparent_black(),
        table_hover = p.hover,
        table_row_border = gpui::transparent_black(),
        tab_active_foreground = p.accent_text,
        list_active = p.sidebar_item_active,
        list_active_border = gpui::transparent_black(),
        selection = p.accent.opacity(0.3),
        popover = if p.dark { c(0x2A2A2C) } else { c(0xFFFFFF) },
        input = p.separator,
    );
    cx.refresh_windows();
}
