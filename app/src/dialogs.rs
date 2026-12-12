//! The toolbar menus and the dialogs for adding papers.

use std::cell::RefCell;
use std::rc::Rc;

use futures::channel::oneshot;
use gpui::{App, AppContext, Context, Entity, FontWeight, ParentElement, Styled, Window, div, px};
use gpui_component::WindowExt;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputState};
use gpui_component::menu::{PopupMenu, PopupMenuItem};
use trellis_core::import::Incoming;
use trellis_core::model::{Author, Paper};
use trellis_core::store::Duplicate;

use crate::theme::{palette, scaled};
use crate::util::{icon, notify, prompt_text};
use crate::workspace::Workspace;

fn rich_item(
    icon_name: &'static str,
    title: &'static str,
    subtitle: &'static str,
    ws: &Entity<Workspace>,
    f: fn(&mut Workspace, &mut Window, &mut Context<Workspace>),
) -> PopupMenuItem {
    let ws = ws.clone();
    PopupMenuItem::element(move |_, cx| {
        let p = palette(cx);
        div()
            .flex()
            .items_start()
            .gap_3()
            .py_1()
            .w(px(250.))
            .child(
                div()
                    .pt(px(2.))
                    .child(icon(icon_name).size(px(16.)).text_color(p.text_secondary)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(scaled(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_size(scaled(11.))
                            .text_color(p.text_secondary)
                            .child(subtitle),
                    ),
            )
    })
    .on_click(move |_, window, cx| ws.update(cx, |ws, cx| f(ws, window, cx)))
}

pub fn add_reference_menu(
    menu: PopupMenu,
    ws: Entity<Workspace>,
    _: &mut Window,
    _: &mut Context<PopupMenu>,
) -> PopupMenu {
    menu.item(PopupMenuItem::element(|_, cx| {
        let p = palette(cx);
        div()
            .flex()
            .flex_col()
            .py_1()
            .child(
                div()
                    .text_size(scaled(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(t!("Add Reference")),
            )
            .child(
                div()
                    .text_size(scaled(11.))
                    .text_color(p.text_secondary)
                    .child(t!("Import files or create a paper from an identifier.")),
            )
    }))
    .separator()
    .item(rich_item(
        "file-text",
        t!("Import Files…"),
        t!("PDFs, folders of PDFs, .bib or .ris files"),
        &ws,
        |ws, window, cx| ws.import_files_prompt(window, cx),
    ))
    .item(rich_item(
        "search",
        t!("Add via DOI…"),
        t!("Fetch metadata from a DOI, arXiv id or ISBN"),
        &ws,
        add_by_doi,
    ))
    .item(rich_item(
        "pencil",
        t!("Manual Add…"),
        t!("Create a paper by typing its details"),
        &ws,
        manual_add,
    ))
}

pub fn share_menu(
    menu: PopupMenu,
    ws: Entity<Workspace>,
    _: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let targets = {
        let w = ws.read(cx);
        if w.selection.is_empty() {
            w.papers_in(w.filter, cx)
        } else {
            w.selection.clone()
        }
    };
    let n = targets.len();
    let heading = if n == 1 {
        t!("Export 1 paper").to_string()
    } else {
        tf!("Export {n} papers", n = n)
    };
    let entry = |label: &'static str,
                 ws: &Entity<Workspace>,
                 targets: &Vec<trellis_core::model::PaperId>,
                 f: fn(
        &mut Workspace,
        Vec<trellis_core::model::PaperId>,
        &mut Window,
        &mut Context<Workspace>,
    )| {
        let ws = ws.clone();
        let targets = targets.clone();
        PopupMenuItem::new(label)
            .disabled(targets.is_empty())
            .on_click(move |_, window, cx| {
                ws.update(cx, |ws, cx| f(ws, targets.clone(), window, cx))
            })
    };
    menu.item(PopupMenuItem::label(heading))
        .item(entry(
            t!("Markdown / TextBundle…"),
            &ws,
            &targets,
            |ws, ids, w, cx| ws.export_notes(ids, w, cx),
        ))
        .item(entry(t!("BibTeX…"), &ws, &targets, |ws, ids, w, cx| {
            ws.export_bibtex(ids, w, cx)
        }))
        .item(entry(t!("RIS…"), &ws, &targets, |ws, ids, w, cx| {
            ws.export_ris(ids, w, cx)
        }))
        .separator()
        .item(entry(
            t!("Copy as Markdown"),
            &ws,
            &targets,
            |ws, ids, w, cx| ws.copy_markdown(&ids, w, cx),
        ))
        .item(entry(t!("Copy BibTeX"), &ws, &targets, |ws, ids, w, cx| {
            ws.copy_bibtex(&ids, w, cx)
        }))
        .item(entry(t!("Copy RIS"), &ws, &targets, |ws, ids, w, cx| {
            ws.copy_ris(&ids, w, cx)
        }))
}

pub fn add_by_doi(_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let ws = cx.entity();
    prompt_text(
        window,
        cx,
        t!("Add via DOI"),
        t!("10.48550/arXiv.1706.03762, 1706.03762 or an ISBN"),
        "",
        t!("Add"),
        move |text, window, cx| {
            ws.update(cx, |ws, cx| {
                crate::jobs::add_identifier(text, ws, window, cx)
            });
        },
    );
}

struct ManualFields {
    title: Entity<InputState>,
    authors: Entity<InputState>,
    year: Entity<InputState>,
    source: Entity<InputState>,
    doi: Entity<InputState>,
}

pub fn manual_add(_: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let mk = |placeholder: &'static str, window: &mut Window, cx: &mut Context<Workspace>| {
        cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
    };
    let f = Rc::new(ManualFields {
        title: mk(t!("Title (required)"), window, cx),
        authors: mk(
            t!("Authors, e.g. Vaswani, Ashish; Shazeer, Noam"),
            window,
            cx,
        ),
        year: mk(t!("Year"), window, cx),
        source: mk(t!("Journal or venue"), window, cx),
        doi: mk(t!("DOI"), window, cx),
    });
    f.title.update(cx, |s, cx| s.focus(window, cx));
    let ws = cx.entity();
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let field = |label: &'static str, input: &Entity<InputState>| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(scaled(11.))
                        .text_color(p.text_secondary)
                        .child(label),
                )
                .child(Input::new(input))
        };
        let f2 = f.clone();
        let ws = ws.clone();
        dialog
            .title(t!("Manual Add"))
            .w(px(460.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .py_2()
                    .child(field(t!("Title"), &f.title))
                    .child(field(t!("Authors"), &f.authors))
                    .child(
                        div()
                            .flex()
                            .gap_3()
                            .child(div().w(px(90.)).child(field(t!("Year"), &f.year)))
                            .child(div().flex_1().child(field(t!("Source"), &f.source))),
                    )
                    .child(field(t!("DOI"), &f.doi)),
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
                    .child(Button::new("add").primary().label(t!("Add")).on_click(
                        move |_, window, cx| {
                            let read = |e: &Entity<InputState>, cx: &App| {
                                e.read(cx).value().trim().to_string()
                            };
                            let title = read(&f2.title, cx);
                            if title.is_empty() {
                                return;
                            }
                            let mut paper = Paper::new(title);
                            paper.authors = Author::parse_list(&read(&f2.authors, cx));
                            paper.year = read(&f2.year, cx).parse().ok();
                            paper.journal = read(&f2.source, cx);
                            paper.doi =
                                trellis_core::identifiers::normalize_doi(&read(&f2.doi, cx));
                            window.close_dialog(cx);
                            ws.update(cx, |ws, cx| {
                                let (colls, tags) = ws.inherited();
                                let inc = Incoming {
                                    paper,
                                    tags: Vec::new(),
                                };
                                if let Some(outcome) =
                                    ws.add_incoming(inc, &colls, &tags, Duplicate::Skip, cx)
                                {
                                    ws.select_paper(outcome.id(), cx);
                                    if matches!(
                                        outcome,
                                        trellis_core::store::AddOutcome::Skipped(_)
                                    ) {
                                        notify(window, cx, t!("Already in your library"));
                                    }
                                }
                            });
                        },
                    )),
            )
    });
}

/// Asks what to do with a duplicate; the answer goes down `tx`.
pub fn duplicate_dialog(
    window: &mut Window,
    cx: &mut App,
    title: String,
    tx: oneshot::Sender<(Duplicate, bool)>,
) {
    let tx = Rc::new(RefCell::new(Some(tx)));
    let all = cx.new(|_| false);
    let send = {
        let tx = tx.clone();
        let all = all.clone();
        Rc::new(
            move |choice: Duplicate, window: &mut Window, cx: &mut App| {
                let apply_all = *all.read(cx);
                if let Some(tx) = tx.borrow_mut().take() {
                    let _ = tx.send((choice, apply_all));
                }
                window.close_dialog(cx);
            },
        )
    };
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = palette(cx);
        let checked = *all.read(cx);
        let all2 = all.clone();
        let (s1, s2) = (send.clone(), send.clone());
        let tx_close = tx.clone();
        dialog
            .title(t!("Duplicate Paper"))
            .w(px(440.))
            .on_close(move |_, _, _| {
                if let Some(tx) = tx_close.borrow_mut().take() {
                    let _ = tx.send((Duplicate::Skip, false));
                }
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .py_1()
                    .child(
                        div()
                            .text_color(p.text_secondary)
                            .child(tf!("“{title}” is already in your library.", title = title)),
                    )
                    .child(
                        Checkbox::new("apply-all")
                            .label(t!("Apply to all duplicates in this import"))
                            .checked(checked)
                            .on_click(move |v, _, cx| {
                                all2.update(cx, |a, cx| {
                                    *a = *v;
                                    cx.notify();
                                })
                            }),
                    ),
            )
            .footer(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("skip")
                            .label(t!("Skip"))
                            .on_click(move |_, window, cx| s1(Duplicate::Skip, window, cx)),
                    )
                    .child(
                        Button::new("replace")
                            .primary()
                            .label(t!("Replace"))
                            .on_click(move |_, window, cx| s2(Duplicate::Replace, window, cx)),
                    ),
            )
    });
}
