//! Small pieces the views share: buttons, a progress bar, section labels.

use rune::{Color, El, Icon, Tx, el, icon, row, text};

use crate::state::Trellis;
use crate::theme::Look;

/// A text button; `primary` fills it with the accent.
pub fn button(
    look: &Look,
    key: &str,
    label: &str,
    primary: bool,
    on_press: impl Fn(&mut Trellis, &mut Tx) + 'static,
) -> El {
    let p = look.p;
    let (fill, ink) = if primary {
        (p.accent, Color::WHITE)
    } else {
        (p.chip, p.text)
    };
    row()
        .key(key.to_string())
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .h(look.px(28.0))
        .px(12.0)
        .center()
        .radius(7.0)
        .fill(fill)
        .hover(if primary {
            p.accent.brightness(1.1)
        } else {
            p.hover
        })
        .on_press(on_press)
        .child(
            text(label.to_string())
                .font(look.ty(13.0, 500.0))
                .color(ink)
                .a11y_hidden(),
        )
}

/// A borderless icon button with a tooltip.
pub fn icon_button(
    look: &Look,
    key: &str,
    glyph: &'static Icon,
    help: &str,
    on_press: impl Fn(&mut Trellis, &mut Tx) + 'static,
) -> El {
    let p = look.p;
    el().key(key.to_string())
        .role("button")
        .label(help.to_string())
        .help(help.to_string())
        .focusable(true)
        .size(look.px(26.0), look.px(26.0))
        .center()
        .radius(13.0)
        .hover(p.hover)
        .on_press(on_press)
        .child(icon(glyph, 15.0).color(p.text_secondary))
}

/// A bar `fraction` (0..=1) full.
pub fn progress_bar(fraction: f32, track: Color, fill: Color, height: f32) -> El {
    let f = fraction.clamp(0.0, 1.0);
    row()
        .w_full()
        .h(height)
        .radius(height / 2.0)
        .fill(track)
        .clip_rounded(height / 2.0)
        .child(el().grow(f).h_full().fill(fill))
        .child(el().grow(1.0 - f).h_full())
}

/// The small capitals over a group of fields.
pub fn section_label(look: &Look, title: &str) -> El {
    text(title.to_uppercase())
        .font(look.ty(11.0, 600.0))
        .color(look.p.text_tertiary)
}

/// A thin line between parts.
pub fn separator(look: &Look) -> El {
    el().w_full().h(1.0).fill(look.p.separator).a11y_hidden()
}
