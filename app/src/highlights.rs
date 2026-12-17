//! Highlights and notes made in a PDF tab. Selecting text in the viewer shows a
//! menu of colors, "Add Note" and "Copy"; clicking a highlight opens it to edit
//! its note or color, or delete it. Highlights are kept in the library, never
//! written into the PDF, and appear beside the PDF's own annotations in the
//! inspector and in exported notes.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    App, AppContext, Context, Hsla, InteractiveElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, WeakEntity, Window, div, hsla, px,
};
use gpui_component::WindowExt;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Textarea, TextareaState};
use trellis_core::model::{Highlight, PaperId};
use trellis_reader::{CreateHighlightFn, PdfView};

use crate::theme::palette;
use crate::workspace::{Workspace, parse_hex};

/// The highlight colors, as Zotero offers them: `(#RRGGBB, name)`.
pub const COLORS: [(&str, &str); 8] = [
    ("#ffd400", "Yellow"),
    ("#ff6666", "Red"),
    ("#5fb236", "Green"),
    ("#2ea8e5", "Blue"),
    ("#a28ae5", "Purple"),
    ("#e56eee", "Magenta"),
    ("#f19837", "Orange"),
    ("#aaaaaa", "Gray"),
];

fn color(hex: &str) -> Hsla {
    parse_hex(hex).unwrap_or(hsla(0.14, 0.95, 0.55, 1.0))
}

/// Connects a paper's viewer to the workspace: the color palette, and what to
/// do when a selection is highlighted or annotated, or a highlight clicked.
///
/// The viewer calls these from inside its own update, so each one defers its
/// work until the viewer is free to be updated again.
pub fn connect(
    view: &mut PdfView,
    ws: WeakEntity<Workspace>,
    paper: PaperId,
    cx: &mut Context<PdfView>,
) {
    view.set_highlight_palette(
        COLORS
            .iter()
            .map(|(hex, _)| (SharedString::from(*hex), color(hex)))
            .collect(),
        cx,
    );
    let create = |with_note: bool| -> CreateHighlightFn {
        let ws = ws.clone();
        Rc::new(
            move |page: usize,
                  quote: String,
                  occurrence: usize,
                  label: SharedString,
                  window: &mut Window,
                  cx: &mut App| {
                let ws = ws.clone();
                window.defer(cx, move |window, cx| {
                    ws.update(cx, |ws, cx| {
                        ws.add_highlight(
                            paper, page, quote, occurrence, &label, with_note, window, cx,
                        )
                    })
                    .ok();
                });
            },
        )
    };
    view.set_on_create_highlight(create(false));
    view.set_on_create_note(create(true));
    view.set_on_highlight(Rc::new(move |id, window, cx| {
        let ws = ws.clone();
        window.defer(cx, move |window, cx| {
            ws.update(cx, |ws, cx| {
                ws.edit_highlight(paper, id as i64, false, window, cx)
            })
            .ok();
        });
    }));
}

impl Workspace {
    #[allow(clippy::too_many_arguments)]
    fn add_highlight(
        &mut self,
        paper: PaperId,
        page: usize,
        quote: String,
        occurrence: usize,
        color: &str,
        with_note: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let color = if color.is_empty() { COLORS[0].0 } else { color };
        let highlight = Highlight {
            id: 0,
            paper_id: paper,
            page_index: page as u32,
            quote,
            occurrence: occurrence as u32,
            color: color.to_string(),
            note: String::new(),
            created: chrono::Utc::now().timestamp(),
        };
        let Some(saved) = self
            .library
            .update(cx, |l, cx| l.mutate(cx, |s| s.add_highlight(highlight)))
        else {
            return;
        };
        self.sync_highlights(paper, cx);
        if with_note {
            self.edit_highlight(paper, saved.id, true, window, cx);
        }
    }

    /// Shows the paper's highlights in its tab, if it has one open.
    pub fn sync_highlights(&mut self, paper: PaperId, cx: &mut Context<Self>) {
        let Some(view) = self
            .reader_tabs
            .iter()
            .find(|t| t.paper == paper)
            .map(|t| t.view.clone())
        else {
            return;
        };
        let marks = self
            .library
            .read(cx)
            .store
            .highlights(paper)
            .iter()
            .map(|h| trellis_reader::Highlight {
                id: h.id as u64,
                page: h.page_index as usize,
                quote: h.quote.clone(),
                occurrence: h.occurrence as usize,
                color: color(&h.color),
                region: None,
            })
            .collect();
        view.update(cx, |v, cx| v.set_highlights(marks, cx));
    }

    /// Opens a highlight to change its color, write its note, or delete it.
    pub fn edit_highlight(
        &mut self,
        paper: PaperId,
        id: i64,
        focus_note: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(highlight) = self
            .library
            .read(cx)
            .store
            .highlights(paper)
            .into_iter()
            .find(|h| h.id == id)
        else {
            return;
        };
        let note = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(t!("Add a note…"))
                .auto_grow(3, 12)
        });
        note.update(cx, |n, cx| n.set_value(highlight.note.clone(), window, cx));
        if focus_note {
            note.update(cx, |n, cx| n.focus(window, cx));
        }
        let chosen = Rc::new(RefCell::new(highlight.color.clone()));
        let ws = cx.weak_entity();

        window.open_dialog(cx, move |dialog, _, cx| {
            let p = palette(cx);
            let current = chosen.borrow().clone();
            let swatches = COLORS.iter().map(|(hex, name)| {
                let chosen = chosen.clone();
                let selected = current == *hex;
                div()
                    .id(SharedString::from(format!("highlight-color-{hex}")))
                    .size(px(20.))
                    .rounded_full()
                    .bg(color(hex))
                    .border_2()
                    .border_color(if selected { p.text } else { p.separator })
                    .cursor_pointer()
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(crate::i18n::t(name))
                            .build(window, cx)
                    })
                    .on_click(move |_, window, _| {
                        *chosen.borrow_mut() = hex.to_string();
                        window.refresh();
                    })
            });
            let save = {
                let (ws, note, chosen, highlight) =
                    (ws.clone(), note.clone(), chosen.clone(), highlight.clone());
                move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                    let mut h = highlight.clone();
                    h.color = chosen.borrow().clone();
                    h.note = note.read(cx).value().trim_end().to_string();
                    window.close_dialog(cx);
                    ws.update(cx, |ws, cx| {
                        ws.library.update(cx, |l, cx| {
                            l.mutate(cx, |s| s.update_highlight(&h));
                        });
                        ws.sync_highlights(paper, cx);
                    })
                    .ok();
                }
            };
            let delete = {
                let (ws, highlight) = (ws.clone(), highlight.clone());
                move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
                    window.close_dialog(cx);
                    ws.update(cx, |ws, cx| {
                        ws.library.update(cx, |l, cx| {
                            l.mutate(cx, |s| s.delete_highlight(&highlight));
                        });
                        ws.sync_highlights(paper, cx);
                    })
                    .ok();
                }
            };
            dialog
                .title(tf!(
                    "Highlight · page {page}",
                    page = highlight.page_index + 1
                ))
                .w(px(460.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .py_1()
                        .child(
                            div()
                                .pl_3()
                                .border_l_4()
                                .border_color(color(&current))
                                .text_sm()
                                .italic()
                                .text_color(p.text_secondary)
                                .max_h(px(120.))
                                .overflow_hidden()
                                .child(highlight.quote.clone()),
                        )
                        .child(div().flex().gap_2().children(swatches))
                        .child(
                            div()
                                .rounded_md()
                                .border_1()
                                .border_color(p.separator)
                                .px_2()
                                .py_1()
                                .child(Textarea::new(&note).appearance(false)),
                        ),
                )
                .footer(
                    div()
                        .w_full()
                        .flex()
                        .gap_2()
                        .child(
                            Button::new("delete-highlight")
                                .danger()
                                .label(t!("Delete"))
                                .on_click(delete),
                        )
                        .child(div().flex_1())
                        .child(
                            Button::new("cancel-highlight")
                                .label(t!("Cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("save-highlight")
                                .primary()
                                .label(t!("Save"))
                                .on_click(save),
                        ),
                )
        });
    }
}
