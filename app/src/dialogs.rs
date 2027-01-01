//! The main window's dialogs, the toolbar's menus and the notices in the
//! corner.

use rune::{
    Color, El, PopupAnchor, PopupItem, PopupMenu, TextEdit, Tx, col, el, icon, row, spacer, text,
    text_input,
};
use trellis_core::import::Incoming;
use trellis_core::model::{Author, Paper};
use trellis_core::store::{AddOutcome, Duplicate};

use crate::icons;
use crate::state::{Modal, Trellis};
use crate::theme::Look;
use crate::util::button;

/// Manual Add's fields.
pub struct Form {
    pub title: TextEdit,
    pub authors: TextEdit,
    pub year: TextEdit,
    pub source: TextEdit,
    pub doi: TextEdit,
}

impl Form {
    fn new() -> Self {
        let mut title = TextEdit::new("");
        title.focused = true;
        Self {
            title,
            authors: TextEdit::new(""),
            year: TextEdit::new(""),
            source: TextEdit::new(""),
            doi: TextEdit::new(""),
        }
    }
}

impl Trellis {
    pub fn close_modal(&mut self, tx: &mut Tx) {
        // A duplicate question closed without an answer skips the paper.
        if matches!(self.modal, Some(Modal::Duplicate { .. })) {
            self.answer_duplicate(Duplicate::Skip, false, tx);
            return;
        }
        self.modal = None;
    }

    /// Return, or the dialog's main button.
    pub fn submit_modal(&mut self, tx: &mut Tx) {
        match self.modal.take() {
            Some(Modal::Prompt { field, on_ok, .. }) => {
                let text = field.text.trim().to_string();
                if !text.is_empty() {
                    on_ok(self, text, tx);
                }
            }
            Some(Modal::Confirm { check, on_ok, .. }) => {
                on_ok(self, check.is_some_and(|(_, on)| on), tx);
            }
            Some(Modal::Form(f)) => self.manual_add(*f, tx),
            Some(Modal::Duplicate { all, title }) => {
                self.modal = Some(Modal::Duplicate { all, title });
                self.answer_duplicate(Duplicate::Replace, all, tx);
            }
            Some(Modal::Highlight(edit)) => self.save_highlight(*edit),
            Some(Modal::About | Modal::NotCopied(_)) | None => {}
        }
    }

    pub fn add_by_doi(&mut self) {
        self.prompt(
            t!("Add via DOI"),
            t!("10.48550/arXiv.1706.03762, 1706.03762 or an ISBN"),
            "",
            t!("Add"),
            |s, text, _| s.add_identifier(text),
        );
    }

    pub fn open_manual_add(&mut self) {
        self.modal = Some(Modal::Form(Box::new(Form::new())));
    }

    fn manual_add(&mut self, f: Form, tx: &mut Tx) {
        let title = f.title.text.trim().to_string();
        if title.is_empty() {
            self.modal = Some(Modal::Form(Box::new(f)));
            tx.focus("form-title", true);
            return;
        }
        let mut paper = Paper::new(title);
        paper.authors = Author::parse_list(f.authors.text.trim());
        paper.year = f.year.text.trim().parse().ok();
        paper.journal = f.source.text.trim().to_string();
        paper.doi = trellis_core::identifiers::normalize_doi(f.doi.text.trim());
        let (colls, tags) = self.inherited();
        let inc = Incoming {
            paper,
            tags: Vec::new(),
        };
        if let Some(outcome) = self.add_incoming(inc, &colls, &tags, Duplicate::Skip) {
            self.select_paper(outcome.id(), tx);
            if matches!(outcome, AddOutcome::Skipped(_)) {
                self.notify(t!("Already in your library"));
            }
        }
    }

    fn form(&mut self) -> Option<&mut Form> {
        match &mut self.modal {
            Some(Modal::Form(f)) => Some(f),
            _ => None,
        }
    }
}

fn field(look: &Look, label: &str, input: El) -> El {
    col()
        .w_full()
        .gap(4.0)
        .child(
            text(label.to_string())
                .font(look.ty(11.0, 400.0))
                .color(look.p.text_secondary),
        )
        .child(input)
}

fn input(look: &Look, key: &str, edit: &TextEdit, placeholder: &str) -> El {
    let p = look.p;
    text_input(edit, look.body())
        .key(key.to_string())
        .label(placeholder.to_string())
        .placeholder(placeholder.to_string(), p.text_tertiary)
        .single_line()
        .align_y(rune::Align::Center)
        .color(p.text)
        .w_full()
        .h(look.px(30.0))
        .px(8.0)
        .radius(6.0)
        .fill(p.window)
        .border(1.0, p.separator)
        .focus_border(p.accent)
}

fn form_input(
    look: &Look,
    key: &'static str,
    edit: &TextEdit,
    placeholder: &str,
    access: fn(&mut Form) -> &mut TextEdit,
) -> El {
    input(look, key, edit, placeholder)
        .on_edit(move |s: &mut Trellis| {
            let f = s.form().expect("the form is open");
            access(f)
        })
        .on_submit(|s: &mut Trellis, tx: &mut Tx| s.submit_modal(tx))
}

/// The dialog in front of the window, if one is open.
pub fn modal_view(s: &Trellis, look: &Look) -> Option<El> {
    let p = look.p;
    let modal = s.modal.as_ref()?;
    let title_el = |t: &str| {
        text(t.to_string())
            .key("modal-title")
            .role("heading")
            .font(look.ty(15.0, 600.0))
            .color(p.text)
    };
    let mut dialog = col()
        .key("dialog")
        .role("dialog")
        .labelled_by("modal-title")
        .w(440.0)
        .max_w_full()
        .padding(20.0)
        .gap(14.0)
        .radius(12.0)
        .fill(if p.dark {
            Color::srgb(0x2A2A2C)
        } else {
            Color::WHITE
        })
        .border(1.0, p.separator)
        .shadow(12.0, 28.0, Color::BLACK.alpha(0.25))
        .modal_tx(true, |s: &mut Trellis, tx: &mut Tx| s.close_modal(tx))
        .on_escape(|s: &mut Trellis, tx: &mut Tx| s.close_modal(tx));
    let cancel = button(look, "modal-cancel", t!("Cancel"), false, |s, tx| {
        s.close_modal(tx)
    });
    let footer = |ok: El| {
        row()
            .w_full()
            .gap(8.0)
            .child(spacer())
            .child(cancel.clone())
            .child(ok.default_button())
    };
    match modal {
        Modal::Prompt {
            title,
            field: edit,
            placeholder,
            ok,
            ..
        } => {
            dialog = dialog
                .child(title_el(title))
                .child(
                    input(look, "prompt-field", edit, placeholder)
                        .on_edit(|s: &mut Trellis| match &mut s.modal {
                            Some(Modal::Prompt { field, .. }) => field,
                            _ => unreachable!("the prompt is open"),
                        })
                        .on_submit(|s: &mut Trellis, tx: &mut Tx| s.submit_modal(tx)),
                )
                .child(footer(button(look, "modal-ok", ok, true, |s, tx| {
                    s.submit_modal(tx)
                })));
        }
        Modal::Confirm {
            title,
            body,
            ok,
            check,
            ..
        } => {
            dialog = dialog.child(title_el(title)).child(
                text(body.clone())
                    .font(look.body())
                    .color(p.text_secondary)
                    .wrap(),
            );
            if let Some((label, on)) = check {
                dialog = dialog.child(checkbox(look, "modal-check", label, *on, |s| {
                    if let Some(Modal::Confirm {
                        check: Some((_, on)),
                        ..
                    }) = &mut s.modal
                    {
                        *on = !*on;
                    }
                }));
            }
            dialog = dialog.child(footer(
                button(look, "modal-ok", ok, true, |s, tx| s.submit_modal(tx)).fill(p.danger),
            ));
        }
        Modal::Duplicate { title, all } => {
            dialog = dialog
                .child(title_el(t!("Duplicate Paper")))
                .child(
                    text(tf!("“{title}” is already in your library.", title = title))
                        .font(look.body())
                        .color(p.text_secondary)
                        .wrap(),
                )
                .child(checkbox(
                    look,
                    "apply-all",
                    t!("Apply to all duplicates in this import"),
                    *all,
                    |s| {
                        if let Some(Modal::Duplicate { all, .. }) = &mut s.modal {
                            *all = !*all;
                        }
                    },
                ))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(spacer())
                        .child(button(look, "dup-skip", t!("Skip"), false, |s, tx| {
                            let all = matches!(s.modal, Some(Modal::Duplicate { all: true, .. }));
                            s.answer_duplicate(Duplicate::Skip, all, tx)
                        }))
                        .child(
                            button(look, "dup-replace", t!("Replace"), true, |s, tx| {
                                s.submit_modal(tx)
                            })
                            .default_button(),
                        ),
                );
        }
        Modal::NotCopied(failed) => {
            let title = if failed.len() == 1 {
                t!("1 PDF could not be copied").to_string()
            } else {
                tf!("{n} PDFs could not be copied", n = failed.len())
            };
            dialog = dialog
                .child(title_el(&title))
                .child(
                    text(t!("Trellis keeps a copy of every PDF in its own folder. These papers still refer to the files below, and nothing was changed. Trellis tries again when it next starts, or from Settings → General."))
                        .font(look.body())
                        .color(p.text_secondary)
                        .wrap(),
                )
                .child(crate::pdf_copies::not_copied_list(look, failed, 240.0))
                .child(row().w_full().child(spacer()).child(
                    button(look, "modal-ok", t!("OK"), true, |s, tx| s.close_modal(tx))
                        .default_button(),
                ));
        }
        Modal::Form(f) => {
            dialog = dialog
                .w(460.0)
                .child(title_el(t!("Manual Add")))
                .child(field(
                    look,
                    t!("Title"),
                    form_input(look, "form-title", &f.title, t!("Title (required)"), |f| {
                        &mut f.title
                    }),
                ))
                .child(field(
                    look,
                    t!("Authors"),
                    form_input(
                        look,
                        "form-authors",
                        &f.authors,
                        t!("Authors, e.g. Vaswani, Ashish; Shazeer, Noam"),
                        |f| &mut f.authors,
                    ),
                ))
                .child(
                    row()
                        .w_full()
                        .gap(12.0)
                        .child(el().w(90.0).child(field(
                            look,
                            t!("Year"),
                            form_input(look, "form-year", &f.year, t!("Year"), |f| &mut f.year),
                        )))
                        .child(el().grow(1.0).child(field(
                            look,
                            t!("Source"),
                            form_input(
                                look,
                                "form-source",
                                &f.source,
                                t!("Journal or venue"),
                                |f| &mut f.source,
                            ),
                        ))),
                )
                .child(field(
                    look,
                    t!("DOI"),
                    form_input(look, "form-doi", &f.doi, t!("DOI"), |f| &mut f.doi),
                ))
                .child(footer(button(
                    look,
                    "modal-ok",
                    t!("Add"),
                    true,
                    |s, tx| s.submit_modal(tx),
                )));
        }
        Modal::Highlight(edit) => {
            dialog = dialog
                .w(460.0)
                .child(title_el(&tf!(
                    "Highlight · page {page}",
                    page = edit.highlight.page_index + 1
                )))
                .child(crate::reader::highlight_dialog(edit, look));
        }
        Modal::About => {
            dialog = dialog
                .w(320.0)
                .items_center()
                .child(icon(&icons::LIBRARY, 48.0).color(p.accent))
                .child(title_el("Trellis"))
                .child(
                    text(tf!(
                        "Version {version}",
                        version = env!("CARGO_PKG_VERSION")
                    ))
                    .font(look.body())
                    .color(p.text_secondary),
                )
                .child(
                    text(t!("A lightweight reference manager, in Rust and Rune."))
                        .font(look.ty(12.0, 400.0))
                        .color(p.text_secondary)
                        .wrap(),
                )
                .child(
                    button(look, "modal-ok", t!("OK"), true, |s, tx| s.close_modal(tx))
                        .default_button(),
                );
        }
    }
    Some(
        el().key("modal-backdrop")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .center()
            .fill(Color::BLACK.alpha(0.3))
            .child(dialog),
    )
}

fn checkbox(look: &Look, key: &str, label: &str, on: bool, toggle: fn(&mut Trellis)) -> El {
    checkbox_with(look, key, label, on, toggle)
}

/// A checkbox with its label; pressing either runs `toggle`.
pub fn checkbox_with(
    look: &Look,
    key: &str,
    label: &str,
    on: bool,
    toggle: impl Fn(&mut Trellis) + 'static,
) -> El {
    let p = look.p;
    row()
        .key(key.to_string())
        .role("checkbox")
        .label(label.to_string())
        .checked(on)
        .focusable(true)
        .gap(8.0)
        .items_center()
        .on_press(move |s: &mut Trellis| toggle(s))
        .child(
            el().size(16.0, 16.0)
                .radius(4.0)
                .center()
                .fill(if on { p.accent } else { Color::TRANSPARENT })
                .border(1.0, if on { p.accent } else { p.text_tertiary })
                .child(if on {
                    icon(&icons::CHECK, 12.0).color(Color::WHITE)
                } else {
                    el()
                }),
        )
        .child(
            text(label.to_string())
                .font(look.body())
                .color(p.text)
                .a11y_hidden(),
        )
}

/// The toolbar's + menu.
pub fn add_reference_menu(anchor: PopupAnchor, tx: &mut Tx) {
    let menu = PopupMenu::new()
        .item(PopupItem::new("heading", t!("Add Reference")).enabled(false))
        .separator()
        .item(PopupItem::new("import", t!("Import Files…")))
        .item(PopupItem::new("doi", t!("Add via DOI…")))
        .item(PopupItem::new("manual", t!("Manual Add…")));
    tx.popup_menu(
        menu,
        anchor,
        |s: &mut Trellis, picked, tx: &mut Tx| match picked {
            Some("import") => s.import_files_prompt(tx),
            Some("doi") => s.add_by_doi(),
            Some("manual") => s.open_manual_add(),
            _ => {}
        },
    );
}

/// The toolbar's export menu, for the selection or else the papers in view.
pub fn share_menu(s: &Trellis, anchor: PopupAnchor, tx: &mut Tx) {
    let targets = s.selection_or_view();
    let n = targets.len();
    let heading = if n == 1 {
        t!("Export 1 paper").to_string()
    } else {
        tf!("Export {n} papers", n = n)
    };
    let some = !targets.is_empty();
    let menu = PopupMenu::new()
        .item(PopupItem::new("heading", heading).enabled(false))
        .item(PopupItem::new("notes", t!("Markdown / TextBundle…")).enabled(some))
        .item(PopupItem::new("bibtex", t!("BibTeX…")).enabled(some))
        .item(PopupItem::new("ris", t!("RIS…")).enabled(some))
        .separator()
        .item(PopupItem::new("copy-md", t!("Copy as Markdown")).enabled(some))
        .item(PopupItem::new("copy-bib", t!("Copy BibTeX")).enabled(some))
        .item(PopupItem::new("copy-ris", t!("Copy RIS")).enabled(some));
    tx.popup_menu(menu, anchor, move |s: &mut Trellis, picked, tx: &mut Tx| {
        let ids = targets.clone();
        match picked {
            Some("notes") => s.export_notes(ids, tx),
            Some("bibtex") => s.export_bibtex(ids, tx),
            Some("ris") => s.export_ris(ids, tx),
            Some("copy-md") => s.copy_markdown(&ids, tx),
            Some("copy-bib") => s.copy_bibtex(&ids, tx),
            Some("copy-ris") => s.copy_ris(&ids, tx),
            _ => {}
        }
    });
}

/// Notices stacked in the bottom right corner.
pub fn notices_view(s: &Trellis, look: &Look) -> Option<El> {
    if s.notices.is_empty() {
        return None;
    }
    let p = look.p;
    let mut stack = col()
        .key("notices")
        .role("status")
        .gap(8.0)
        .items_end()
        .pin(None, None, Some(16.0), Some(16.0));
    for n in &s.notices {
        let id = n.id;
        stack = stack.child(
            row()
                .key(format!("notice-{id}"))
                .max_w(360.0)
                .px(14.0)
                .py(10.0)
                .gap(8.0)
                .items_center()
                .radius(10.0)
                .fill(if p.dark {
                    Color::srgb(0x2C2C2E)
                } else {
                    Color::WHITE
                })
                .border(1.0, p.separator)
                .shadow(6.0, 18.0, Color::BLACK.alpha(0.18))
                .on_press(move |s: &mut Trellis| s.notices.retain(|n| n.id != id))
                .child(
                    icon(
                        if n.error {
                            &icons::CIRCLE_ALERT
                        } else {
                            &icons::CHECK
                        },
                        14.0,
                    )
                    .color(if n.error { p.danger } else { p.accent }),
                )
                .child(
                    text(n.text.clone())
                        .font(look.body())
                        .color(p.text)
                        .wrap()
                        .shrink(),
                ),
        );
    }
    Some(stack)
}
