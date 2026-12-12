//! Small UI helpers shared by the views: icons, prompts and confirmations.

use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Entity, IntoElement, ParentElement, SharedString, Styled, Window, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::notification::Notification;
use gpui_component::{Icon, WindowExt};

use crate::theme::{palette, scaled};

/// A Lucide icon by name (the full set is bundled).
/// The icon that stands for a paper's type, in the table and the inspector.
pub fn type_icon(t: trellis_core::model::PaperType) -> &'static str {
    use trellis_core::model::PaperType;
    match t {
        PaperType::Article => "newspaper",
        PaperType::Book => "book",
        PaperType::InBook => "book-open",
        PaperType::InCollection => "book-copy",
        PaperType::InProceedings => "presentation",
        PaperType::Proceedings => "book-marked",
        PaperType::Thesis => "graduation-cap",
        PaperType::Report => "clipboard-list",
        PaperType::Online => "globe",
        PaperType::Dataset => "database",
        PaperType::Software => "file-code",
        PaperType::Patent => "file-badge",
        PaperType::Manuscript => "file-pen",
        PaperType::Preprint => "file-clock",
        PaperType::Misc => "file-text",
    }
}

/// The colour of a paper type's icon: one hue per family (blue articles, amber
/// books, violet conference work, red-orange preprints, …), a deeper shade on
/// light backgrounds and a lighter one on dark.
pub fn type_color(t: trellis_core::model::PaperType, dark: bool) -> gpui::Hsla {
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
    gpui::rgb(if dark { dark_shade } else { light }).into()
}

pub fn icon(name: &str) -> Icon {
    Icon::empty().path(SharedString::from(format!("icons/{name}.svg")))
}

pub fn notify(window: &mut Window, cx: &mut App, message: impl Into<SharedString>) {
    window.push_notification(Notification::new().message(message), cx);
}

pub fn notify_error(window: &mut Window, cx: &mut App, message: impl Into<SharedString>) {
    window.push_notification(Notification::error(message), cx);
}

type OnText = Rc<dyn Fn(String, &mut Window, &mut App)>;

/// A one-field dialog. `on_ok` receives the trimmed text; empty text is ignored.
pub fn prompt_text(
    window: &mut Window,
    cx: &mut App,
    title: impl Into<SharedString>,
    placeholder: impl Into<SharedString>,
    initial: impl Into<SharedString>,
    ok_label: impl Into<SharedString>,
    on_ok: impl Fn(String, &mut Window, &mut App) + 'static,
) {
    let title: SharedString = title.into();
    let ok_label: SharedString = ok_label.into();
    let placeholder: SharedString = placeholder.into();
    let initial: SharedString = initial.into();
    let input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(initial)
    });
    let on_ok: OnText = Rc::new(on_ok);
    let submit = {
        let input = input.clone();
        let on_ok = on_ok.clone();
        Rc::new(move |window: &mut Window, cx: &mut App| {
            let text = input.read(cx).value().trim().to_string();
            if text.is_empty() {
                return;
            }
            window.close_dialog(cx);
            on_ok(text, window, cx);
        })
    };
    {
        let submit = submit.clone();
        let sub = window.subscribe(&input, cx, move |_, ev: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = ev {
                submit(window, cx);
            }
        });
        sub.detach();
    }
    input.update(cx, |i, cx| i.focus(window, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        let submit = submit.clone();
        dialog
            .title(title.clone())
            .w(px(400.))
            .child(div().py_2().child(Input::new(&input)))
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel")
                            .label(t!("Cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("ok")
                            .primary()
                            .label(ok_label.clone())
                            .on_click(move |_, window, cx| submit(window, cx)),
                    ),
            )
    });
}

/// A yes/no confirmation. With `option`, a checkbox whose value is passed to
/// `on_confirm`.
pub fn confirm(
    window: &mut Window,
    cx: &mut App,
    title: impl Into<SharedString>,
    message: impl Into<SharedString>,
    confirm_label: impl Into<SharedString>,
    option: Option<(SharedString, bool)>,
    on_confirm: impl Fn(bool, &mut Window, &mut App) + 'static,
) {
    let title: SharedString = title.into();
    let message: SharedString = message.into();
    let confirm_label: SharedString = confirm_label.into();
    let checked: Entity<bool> = cx.new(|_| option.as_ref().is_some_and(|(_, v)| *v));
    let on_confirm = Rc::new(on_confirm);
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let on_confirm = on_confirm.clone();
        let checked_now = *checked.read(cx);
        let checked2 = checked.clone();
        let checked3 = checked.clone();
        dialog
            .title(title.clone())
            .w(px(420.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .py_1()
                    .child(div().text_color(p.text_secondary).child(message.clone()))
                    .when_some(option.clone(), |d, (label, _)| {
                        d.child(
                            Checkbox::new("confirm-option")
                                .label(label)
                                .checked(checked_now)
                                .on_click(move |v, _, cx| {
                                    checked2.update(cx, |c, cx| {
                                        *c = *v;
                                        cx.notify();
                                    })
                                }),
                        )
                    }),
            )
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel")
                            .label(t!("Cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("confirm")
                            .danger()
                            .label(confirm_label.clone())
                            .on_click(move |_, window, cx| {
                                let v = *checked3.read(cx);
                                window.close_dialog(cx);
                                on_confirm(v, window, cx);
                            }),
                    ),
            )
    });
}

/// A small caps section heading.
pub fn section_label(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let p = palette(cx);
    div()
        .text_size(scaled(11.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(p.text_secondary)
        .child(text.into())
}

/// Asks the allocator to give memory it is caching after frees back to the
/// operating system, once the frames that still hold freed page bitmaps have
/// been drawn. glibc keeps freed memory in its arenas; macOS maps the big
/// blocks directly (see `large_alloc`), and Windows does the same itself.
pub fn return_freed_memory_soon(cx: &mut App) {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    cx.background_executor()
        .spawn({
            let timer = cx
                .background_executor()
                .timer(std::time::Duration::from_secs(1));
            async move {
                timer.await;
                unsafe extern "C" {
                    fn malloc_trim(pad: usize) -> i32;
                }
                // SAFETY: malloc_trim only releases free memory back to the system.
                unsafe { malloc_trim(0) };
            }
        })
        .detach();
    #[cfg(not(all(target_os = "linux", target_env = "gnu")))]
    let _ = cx;
}
