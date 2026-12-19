//! Trellis's palette and type, and the rune-kit `Kit` built from them.

use rune::{Color, TextStyle};
use rune_kit::{Kit, PaletteSeed};
use trellis_core::settings::{Appearance, DEFAULT_FONT_SIZE, General};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub window: Color,
    pub sidebar: Color,
    pub sidebar_item_active: Color,
    pub content: Color,
    pub inspector: Color,
    pub text: Color,
    pub text_secondary: Color,
    pub text_tertiary: Color,
    pub separator: Color,
    pub accent: Color,
    pub accent_text: Color,
    pub selection: Color,
    pub on_selection: Color,
    pub hover: Color,
    pub star: Color,
    pub chip: Color,
    pub capsule: Color,
    pub drop: Color,
    pub danger: Color,
}

fn c(v: u32) -> Color {
    Color::srgb(v)
}

fn ca(v: u32) -> Color {
    Color::srgba(v)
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
            danger: c(0xD92D20),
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
            danger: c(0xF97066),
        }
    }

    /// The palette for the user's appearance setting, given the system's.
    pub fn for_appearance(appearance: Appearance, system_dark: bool) -> Self {
        if is_dark(appearance, system_dark) {
            Self::dark()
        } else {
            Self::light()
        }
    }
}

pub fn is_dark(appearance: Appearance, system_dark: bool) -> bool {
    match appearance {
        Appearance::Light => false,
        Appearance::Dark => true,
        Appearance::System => system_dark,
    }
}

/// Everything a view needs to draw: the palette, the type scale and the kit.
#[derive(Clone)]
pub struct Look {
    pub p: Palette,
    /// The user's font size over the design size (13 points).
    pub scale: f32,
    pub kit: Kit,
}

impl Look {
    pub fn new(general: &General, system_dark: bool) -> Self {
        let p = Palette::for_appearance(general.appearance, system_dark);
        let scale = f32::from(general.font_size) / f32::from(DEFAULT_FONT_SIZE);
        let kit = Kit::from_palette(PaletteSeed {
            bg: p.window,
            fg: p.text,
            accent: p.accent,
        })
        .with_text_scale(scale);
        Self { p, scale, kit }
    }

    /// Text at `size` design points and `weight`, scaled to the user's font size.
    pub fn ty(&self, size: f32, weight: f32) -> TextStyle {
        TextStyle::new(size * self.scale, weight)
    }

    pub fn body(&self) -> TextStyle {
        self.ty(13.0, 400.0)
    }

    pub fn small(&self) -> TextStyle {
        self.ty(11.0, 400.0)
    }

    /// A design length scaled to the user's font size.
    pub fn px(&self, design: f32) -> f32 {
        design * self.scale
    }
}

pub fn parse_hex(hex: &str) -> Option<Color> {
    let h = hex.trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).ok()?;
    (h.len() == 6).then(|| Color::srgb(v))
}

/// The colour of a paper type's icon: one hue per family (blue articles, amber
/// books, violet conference work, red-orange preprints, …), a deeper shade on
/// light backgrounds and a lighter one on dark.
pub fn type_color(t: trellis_core::model::PaperType, dark: bool) -> Color {
    use trellis_core::model::PaperType;
    // (light, dark)
    let (light, dark_shade) = match t {
        PaperType::Article => (0x2563eb, 0x60a5fa),
        PaperType::Book => (0xb45309, 0xfbbf24),
        PaperType::InBook | PaperType::InCollection => (0xd97706, 0xfcd34d),
        PaperType::InProceedings => (0x7c3aed, 0xa78bfa),
        PaperType::Proceedings => (0x6d28d9, 0xc4b5fd),
        PaperType::Thesis => (0x0f766e, 0x2dd4bf),
        PaperType::Report => (0x475569, 0x94a3b8),
        PaperType::Online => (0x0e7490, 0x22d3ee),
        PaperType::Dataset => (0x047857, 0x34d399),
        PaperType::Software => (0x4338ca, 0x818cf8),
        PaperType::Patent => (0xbe123c, 0xfb7185),
        PaperType::Manuscript => (0xbe185d, 0xf472b6),
        PaperType::Preprint => (0xc2410c, 0xfb923c),
        PaperType::Misc => (0x6b7280, 0x9ca3af),
    };
    Color::srgb(if dark { dark_shade } else { light })
}

pub fn type_icon(t: trellis_core::model::PaperType) -> &'static rune::Icon {
    use crate::icons::*;
    use trellis_core::model::PaperType;
    match t {
        PaperType::Article => &NEWSPAPER,
        PaperType::Book => &BOOK,
        PaperType::InBook => &BOOK_OPEN,
        PaperType::InCollection => &BOOK_COPY,
        PaperType::InProceedings => &PRESENTATION,
        PaperType::Proceedings => &BOOK_MARKED,
        PaperType::Thesis => &GRADUATION_CAP,
        PaperType::Report => &CLIPBOARD_LIST,
        PaperType::Online => &GLOBE,
        PaperType::Dataset => &DATABASE,
        PaperType::Software => &FILE_CODE,
        PaperType::Patent => &FILE_BADGE,
        PaperType::Manuscript => &FILE_PEN,
        PaperType::Preprint => &FILE_CLOCK,
        PaperType::Misc => &FILE_TEXT,
    }
}
