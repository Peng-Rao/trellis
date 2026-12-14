//! The right-hand inspector: editable metadata and extracted annotations.

use std::sync::Arc;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, Focusable, FontWeight, Image, ImageFormat,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, div, img, px,
};
use gpui_component::Sizable;
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::rating::Rating;
use trellis_core::model::{Annotation, Author, Paper, PaperId, PaperType};

use crate::library::Library;
use crate::theme::{MONO, SERIF, palette, scaled};
use crate::util::{icon, section_label, type_color, type_icon};
use crate::workspace::{Workspace, parse_hex};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Field {
    Title,
    Authors,
    Year,
    Journal,
    Doi,
    Volume,
    Issue,
    Pages,
    Isbn,
    Citekey,
    Abstract,
    Note,
}

impl Field {
    /// The hint an empty field shows.
    fn placeholder(self) -> &'static str {
        match self {
            Field::Title => t!("Title"),
            Field::Authors => t!("Authors"),
            Field::Citekey => "citekey",
            Field::Abstract => t!("No abstract"),
            Field::Note => t!("Add a note…"),
            _ => "—",
        }
    }
}

enum FieldState {
    Line(Entity<InputState>),
    Area(Entity<TextareaState>),
}

impl FieldState {
    fn value(&self, cx: &App) -> String {
        match self {
            FieldState::Line(s) => s.read(cx).value().to_string(),
            FieldState::Area(s) => s.read(cx).value().to_string(),
        }
    }

    fn set(&self, value: String, window: &mut Window, cx: &mut App) {
        match self {
            FieldState::Line(s) => s.update(cx, |s, cx| s.set_value(value, window, cx)),
            FieldState::Area(s) => s.update(cx, |s, cx| s.set_value(value, window, cx)),
        }
    }

    fn focused(&self, window: &Window, cx: &App) -> bool {
        match self {
            FieldState::Line(s) => s.read(cx).focus_handle(cx).is_focused(window),
            FieldState::Area(s) => s.read(cx).focus_handle(cx).is_focused(window),
        }
    }
}

pub struct Inspector {
    library: Entity<Library>,
    workspace: WeakEntity<Workspace>,
    target: Vec<PaperId>,
    /// The paper and its modification stamp the fields were last filled from.
    loaded: Option<(PaperId, i64)>,
    tab: usize,
    abstract_open: bool,
    notes_open: bool,
    fields: Vec<(Field, FieldState)>,
    annotations: Vec<(Annotation, Option<Arc<Image>>)>,
    annotations_for: Option<(PaperId, Option<i64>, usize, u64)>,
    /// The interface language the placeholders were set in.
    language: usize,
    _subs: Vec<Subscription>,
}

impl Inspector {
    pub fn new(
        library: Entity<Library>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut fields = Vec::new();
        let mut subs = Vec::new();
        let line = |placeholder: &str, window: &mut Window, cx: &mut Context<Self>| {
            let placeholder = placeholder.to_string();
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
        };
        let area = |placeholder: &str, rows: usize, window: &mut Window, cx: &mut Context<Self>| {
            let placeholder = placeholder.to_string();
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .placeholder(placeholder)
                    .auto_grow(1, rows)
            })
        };
        for (field, multi, rows) in [
            (Field::Title, true, 6),
            (Field::Authors, true, 8),
            (Field::Year, false, 1),
            (Field::Journal, false, 1),
            (Field::Doi, false, 1),
            (Field::Volume, false, 1),
            (Field::Issue, false, 1),
            (Field::Pages, false, 1),
            (Field::Isbn, false, 1),
            (Field::Citekey, false, 1),
            (Field::Abstract, true, 40),
            (Field::Note, true, 40),
        ] {
            let placeholder = field.placeholder();
            let state = if multi {
                let s = area(placeholder, rows, window, cx);
                subs.push(cx.subscribe_in(
                    &s,
                    window,
                    move |this, _, ev: &InputEvent, window, cx| {
                        if matches!(ev, InputEvent::Blur) {
                            this.commit(field, window, cx);
                        }
                    },
                ));
                FieldState::Area(s)
            } else {
                let s = line(placeholder, window, cx);
                subs.push(cx.subscribe_in(
                    &s,
                    window,
                    move |this, _, ev: &InputEvent, window, cx| {
                        if matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                            this.commit(field, window, cx);
                        }
                    },
                ));
                FieldState::Line(s)
            };
            fields.push((field, state));
        }
        subs.push(cx.observe(&library, |_, _, cx| cx.notify()));
        Self {
            library,
            workspace,
            target: Vec::new(),
            loaded: None,
            tab: 0,
            abstract_open: true,
            notes_open: true,
            fields,
            annotations: Vec::new(),
            annotations_for: None,
            language: crate::i18n::revision(),
            _subs: subs,
        }
    }

    pub fn set_target(&mut self, ids: Vec<PaperId>, cx: &mut Context<Self>) {
        self.target = ids;
        cx.notify();
    }

    fn field(&self, f: Field) -> &FieldState {
        &self.fields.iter().find(|(k, _)| *k == f).unwrap().1
    }

    fn paper(&self, cx: &App) -> Option<Paper> {
        match self.target.as_slice() {
            [id] => self.library.read(cx).store.lib.paper(*id).cloned(),
            _ => None,
        }
    }

    /// Fills the fields from the paper when the selection or the paper changed,
    /// leaving a field the user is typing in alone.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = self.paper(cx) else {
            self.loaded = None;
            return;
        };
        let stamp = (p.id, p.date_modified);
        if self.loaded == Some(stamp) {
            return;
        }
        let same_paper = self.loaded.is_some_and(|(id, _)| id == p.id);
        self.loaded = Some(stamp);
        let mut areas = Vec::new();
        for (field, state) in &self.fields {
            if same_paper && state.focused(window, cx) {
                continue;
            }
            let value = value_of(&p, *field);
            if let FieldState::Area(area) = state {
                areas.push((area.clone(), value.clone()));
            }
            state.set(value, window, cx);
        }
        // An auto-growing text area that hasn't been laid out yet doesn't know
        // its width, so its first frame sizes it as if nothing wrapped and a
        // long title or abstract is clipped. Setting the value again once it
        // has a layout makes it measure the wrapped text.
        cx.on_next_frame(window, move |_, window, cx| {
            for (area, value) in areas {
                let state = area.read(cx);
                if state.focus_handle(cx).is_focused(window) || state.value() != value.as_str() {
                    continue;
                }
                area.update(cx, |a, cx| a.set_value(value, window, cx));
            }
        });
    }

    fn commit(&mut self, field: Field, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut p) = self.paper(cx) else { return };
        let value = self.field(field).value(cx);
        if value == value_of(&p, field) {
            return;
        }
        let v = value.trim().to_string();
        match field {
            Field::Title => p.title = v.replace('\n', " "),
            Field::Authors => p.authors = Author::parse_list(&v),
            Field::Year => {
                if v.is_empty() {
                    p.year = None;
                } else if let Ok(y) = v.parse() {
                    p.year = Some(y);
                } else {
                    self.field(field).set(value_of(&p, field), window, cx);
                    return;
                }
            }
            Field::Journal => p.journal = v,
            Field::Doi => p.doi = trellis_core::identifiers::normalize_doi(&v),
            Field::Volume => p.volume = v,
            Field::Issue => p.issue = v,
            Field::Pages => p.pages = v,
            Field::Isbn => p.isbn = v.replace(char::is_whitespace, ""),
            Field::Citekey => p.citekey = v.replace(char::is_whitespace, ""),
            Field::Abstract => p.abstract_text = v,
            Field::Note => {
                self.library.update(cx, |l, cx| {
                    l.mutate(cx, |s| s.set_note(p.id, value.trim_end(), false));
                });
                return;
            }
        }
        self.library.update(cx, |l, cx| {
            l.mutate(cx, |s| s.update(&p));
        });
    }

    fn load_annotations(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.paper(cx) else {
            self.annotations.clear();
            self.annotations_for = None;
            return;
        };
        let count = self
            .library
            .read(cx)
            .store
            .lib
            .annotation_counts
            .get(&p.id)
            .copied()
            .unwrap_or(0);
        let revision = self.library.read(cx).store.lib.highlights_revision;
        let key = (p.id, p.pdf_mtime, count, revision);
        if self.annotations_for == Some(key) {
            return;
        }
        self.annotations_for = Some(key);
        self.annotations = self
            .library
            .read(cx)
            .store
            .annotations(p.id)
            .into_iter()
            .map(|a| {
                let image = a
                    .image_png
                    .clone()
                    .map(|png| Arc::new(Image::from_bytes(ImageFormat::Png, png)));
                (a, image)
            })
            .collect();
    }

    fn line_input(&self, f: Field, mono: bool) -> AnyElement {
        let FieldState::Line(state) = self.field(f) else {
            unreachable!()
        };
        div()
            .flex_1()
            .child(
                Input::new(state)
                    .appearance(false)
                    .small()
                    .px_0()
                    .text_size(scaled(13.))
                    .when(mono, |i| i.font_family(MONO).text_size(scaled(12.))),
            )
            .into_any_element()
    }

    fn area_input(&self, f: Field) -> Textarea {
        let FieldState::Area(state) = self.field(f) else {
            unreachable!()
        };
        Textarea::new(state).appearance(false).px_0()
    }

    fn render_metadata(
        &mut self,
        p: &Paper,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pal = palette(cx);
        let lib = self.library.read(cx).store.lib.clone();
        let id = p.id;
        let ws = self.workspace.clone();
        let collections: Vec<(trellis_core::model::CollectionId, String)> = lib
            .collections_of(id)
            .iter()
            .map(|c| (c.id, lib.collection_path(c.id)))
            .collect();
        let tags: Vec<(trellis_core::model::TagId, String, Option<String>)> = lib
            .tags_of(id)
            .iter()
            .map(|t| (t.id, t.name.clone(), t.color.clone()))
            .collect();

        let label = |text: &'static str| {
            div()
                .w(px(74.))
                .flex_none()
                .text_size(scaled(11.))
                .text_color(pal.text_secondary)
                .child(text)
        };
        let row = |l: &'static str, content: AnyElement| {
            div()
                .flex()
                .items_center()
                .min_h(px(28.))
                .child(label(l))
                .child(content)
        };

        let dark = pal.dark;
        let type_menu = {
            let library = self.library.clone();
            Button::new("paper-type")
                .ghost()
                .xsmall()
                .icon(icon(type_icon(p.paper_type)).text_color(type_color(p.paper_type, dark)))
                .label(crate::i18n::t(p.paper_type.label()).to_uppercase())
                .dropdown_menu(move |mut menu, _, _| {
                    for t in PaperType::ALL {
                        let library = library.clone();
                        menu = menu.item(
                            PopupMenuItem::new(crate::i18n::t(t.label()))
                                .icon(icon(type_icon(t)).text_color(type_color(t, dark)))
                                .on_click(move |_, _, cx| {
                                    library.update(cx, |l, cx| {
                                        if let Some(mut p) = l.store.lib.paper(id).cloned() {
                                            p.paper_type = t;
                                            l.mutate(cx, |s| s.update(&p));
                                        }
                                    });
                                }),
                        );
                    }
                    menu
                })
        };

        let chip = |label: String,
                    color: Option<gpui::Hsla>,
                    on_remove: Box<dyn Fn(&mut App)>,
                    key: SharedString| {
            div()
                .id(key)
                .group("chip")
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .h(scaled(22.))
                .rounded(px(6.))
                .bg(pal.chip)
                .text_size(scaled(12.))
                .when_some(color, |d, c| {
                    d.child(div().size(px(7.)).rounded_full().bg(c))
                })
                .child(label)
                .child(
                    div()
                        .id("remove")
                        .invisible()
                        .group_hover("chip", |s| s.visible())
                        .child(icon("x").size(px(10.)).text_color(pal.text_secondary))
                        .on_click(move |_, _, cx| on_remove(cx)),
                )
        };

        let coll_chips: Vec<AnyElement> = collections
            .iter()
            .map(|(cid, name)| {
                let ws = ws.clone();
                let cid = *cid;
                chip(
                    name.clone(),
                    None,
                    Box::new(move |cx| {
                        if let Some(ws) = ws.upgrade() {
                            ws.update(cx, |ws, cx| ws.set_collection(&[id], cid, false, cx));
                        }
                    }),
                    format!("coll-chip-{cid}").into(),
                )
                .into_any_element()
            })
            .collect();
        let tag_chips: Vec<AnyElement> = tags
            .iter()
            .map(|(tid, name, color)| {
                let ws = ws.clone();
                let tid = *tid;
                chip(
                    name.clone(),
                    color.as_deref().and_then(parse_hex),
                    Box::new(move |cx| {
                        if let Some(ws) = ws.upgrade() {
                            ws.update(cx, |ws, cx| ws.set_tag(&[id], tid, false, cx));
                        }
                    }),
                    format!("tag-chip-{tid}").into(),
                )
                .into_any_element()
            })
            .collect();

        let add_collection = {
            let ws = ws.clone();
            Button::new("add-coll-to-paper")
                .ghost()
                .xsmall()
                .icon(icon("plus"))
                .dropdown_menu(move |mut menu, _, cx| {
                    let library = Library::global(cx);
                    let lib = &library.read(cx).store.lib;
                    let mine = lib.paper_collections.get(&id).cloned().unwrap_or_default();
                    for (cid, name, depth) in crate::menus::collection_rows(lib) {
                        let ws = ws.clone();
                        let on = mine.contains(&cid);
                        menu = menu.item(
                            PopupMenuItem::new(format!("{}{}", "    ".repeat(depth), name))
                                .checked(on)
                                .on_click(move |_, _, cx| {
                                    if let Some(ws) = ws.upgrade() {
                                        ws.update(cx, |ws, cx| {
                                            ws.set_collection(&[id], cid, !on, cx)
                                        });
                                    }
                                }),
                        );
                    }
                    let ws = ws.clone();
                    menu.separator()
                        .item(PopupMenuItem::new(t!("New Collection…")).on_click(
                            move |_, window, cx| {
                                if let Some(ws) = ws.upgrade() {
                                    ws.update(cx, |ws, cx| {
                                        ws.new_collection_for(None, vec![id], window, cx)
                                    });
                                }
                            },
                        ))
                })
        };
        let add_tag = {
            let ws = ws.clone();
            Button::new("add-tag-to-paper")
                .ghost()
                .xsmall()
                .icon(icon("plus"))
                .dropdown_menu(move |mut menu, _, cx| {
                    let library = Library::global(cx);
                    let lib = &library.read(cx).store.lib;
                    let mine = lib.paper_tags.get(&id).cloned().unwrap_or_default();
                    for t in &lib.tags {
                        let ws = ws.clone();
                        let tid = t.id;
                        let on = mine.contains(&tid);
                        menu = menu.item(PopupMenuItem::new(t.name.clone()).checked(on).on_click(
                            move |_, _, cx| {
                                if let Some(ws) = ws.upgrade() {
                                    ws.update(cx, |ws, cx| ws.set_tag(&[id], tid, !on, cx));
                                }
                            },
                        ));
                    }
                    let ws = ws.clone();
                    menu.separator()
                        .item(
                            PopupMenuItem::new(t!("New Tag…")).on_click(move |_, window, cx| {
                                if let Some(ws) = ws.upgrade() {
                                    ws.update(cx, |ws, cx| ws.new_tag_for(vec![id], window, cx));
                                }
                            }),
                        )
                })
        };

        let rating = p.rating;
        let library = self.library.clone();
        let pdf_line: AnyElement = match &p.pdf_path {
            Some(path) => {
                let exists = path.is_file();
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let ws = ws.clone();
                div()
                    .id("pdf-link")
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_1()
                    .overflow_hidden()
                    .cursor_pointer()
                    .text_size(scaled(12.))
                    .text_color(if exists {
                        pal.accent_text
                    } else {
                        pal.text_tertiary
                    })
                    .child(icon("file-text").size(px(12.)))
                    .child(
                        div()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(if exists {
                                name
                            } else {
                                tf!("{name} (missing)", name = name)
                            }),
                    )
                    .on_click(move |_, window, cx| {
                        if let Some(ws) = ws.upgrade() {
                            ws.update(cx, |ws, cx| ws.open_pdfs(&[id], window, cx));
                        }
                    })
                    .into_any_element()
            }
            None => {
                let ws = ws.clone();
                Button::new("attach-pdf")
                    .ghost()
                    .xsmall()
                    .label(t!("Attach PDF…"))
                    .on_click(move |_, window, cx| {
                        if let Some(ws) = ws.upgrade() {
                            ws.update(cx, |ws, cx| ws.replace_pdf(id, window, cx));
                        }
                    })
                    .into_any_element()
            }
        };

        let refresh = {
            let ws = ws.clone();
            Button::new("refresh-metadata")
                .ghost()
                .xsmall()
                .icon(icon("rotate-cw"))
                .tooltip(t!("Refresh Metadata"))
                .on_click(move |_, window, cx| {
                    if let Some(ws) = ws.upgrade() {
                        ws.update(cx, |ws, cx| ws.refresh_metadata(vec![id], window, cx));
                    }
                })
        };
        // The journal's impact, once looked up (see `trellis_core::journals`).
        let impact = trellis_core::journals::has_impact(p)
            .then(|| lib.journals.get(&trellis_core::journals::key(&p.journal)))
            .flatten()
            .and_then(|j| {
                j.impact
                    .map(|v| (trellis_core::journals::format(v), j.name.clone(), j.h_index))
            })
            .map(|(value, journal, h_index)| {
                let tip = format!(
                    "{journal}\n{}",
                    t!("OpenAlex's two-year mean citedness: last year's citations per work the journal published in the two years before. Close to, but not the same as, Clarivate's Journal Impact Factor.")
                );
                div()
                    .id("impact")
                    .flex()
                    .items_baseline()
                    .gap_2()
                    .text_size(scaled(13.))
                    .child(value)
                    .children(h_index.map(|h| {
                        div()
                            .text_size(scaled(11.))
                            .text_color(pal.text_secondary)
                            .child(tf!("h-index {n}", n = h))
                    }))
                    .tooltip(move |window, cx| {
                        gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                    })
                    .into_any_element()
            });
        // Books and their chapters are found by ISBN; other papers rarely have one.
        let show_isbn = !p.isbn.is_empty()
            || matches!(
                p.paper_type,
                PaperType::Book
                    | PaperType::InBook
                    | PaperType::InCollection
                    | PaperType::Proceedings
            );
        let open_doi = (!p.doi.is_empty()).then(|| {
            let doi = p.doi.clone();
            Button::new("open-doi")
                .ghost()
                .xsmall()
                .icon(icon("external-link"))
                .on_click(move |_, _, cx| cx.open_url(&format!("https://doi.org/{doi}")))
        });

        let abstract_open = self.abstract_open;
        let notes_open = self.notes_open;
        let _ = window;
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .ml(px(-8.))
                            .text_color(pal.text_secondary)
                            .child(type_menu),
                    )
                    .child(
                        Button::new("open-pdf-top")
                            .ghost()
                            .xsmall()
                            .icon(icon("file-text"))
                            .tooltip(t!("Open PDF"))
                            .on_click({
                                let ws = ws.clone();
                                move |_, window, cx| {
                                    if let Some(ws) = ws.upgrade() {
                                        ws.update(cx, |ws, cx| ws.open_pdfs(&[id], window, cx));
                                    }
                                }
                            }),
                    ),
            )
            .child(
                self.area_input(Field::Title)
                    .font_family(SERIF)
                    .text_size(scaled(18.))
                    .font_weight(FontWeight::BOLD)
                    .line_height(scaled(24.))
                    .text_color(pal.text),
            )
            .child(
                self.area_input(Field::Authors)
                    .text_size(scaled(12.5))
                    .line_height(scaled(19.))
                    .text_color(pal.text_secondary),
            )
            .child(
                div()
                    .text_color(pal.text_tertiary)
                    .child(self.line_input(Field::Citekey, true)),
            )
            .child(div().h(px(14.)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(section_label(t!("CITATION"), cx))
                    .child(refresh),
            )
            .child(row(t!("Year"), self.line_input(Field::Year, false)))
            .child(row(t!("Source"), self.line_input(Field::Journal, false)))
            .when_some(impact, |d, impact| {
                d.child(row(t!("Impact Factor"), impact))
            })
            .child(row(
                t!("DOI"),
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .child(self.line_input(Field::Doi, true))
                    .children(open_doi)
                    .into_any_element(),
            ))
            // One row each, like the fields above: sharing a row squeezed the
            // values out of sight in a narrow inspector.
            .child(row(t!("Volume"), self.line_input(Field::Volume, false)))
            .child(row(t!("Issue"), self.line_input(Field::Issue, false)))
            .child(row(t!("Pages"), self.line_input(Field::Pages, false)))
            .when(show_isbn, |d| {
                d.child(row(t!("ISBN"), self.line_input(Field::Isbn, true)))
            })
            .child(div().h(px(14.)))
            .child(section_label(t!("LIBRARY"), cx))
            .child(row(
                t!("Rating"),
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Rating::new("rating")
                            .small()
                            .color(pal.star)
                            .max(5)
                            .value(rating as usize)
                            .on_click(move |v, _, cx| {
                                let v = *v as u8;
                                let new = if v == rating { 0 } else { v };
                                library.update(cx, |l, cx| {
                                    l.mutate(cx, |s| s.set_rating(&[id], new));
                                });
                            }),
                    )
                    .when(rating == 0, |d| {
                        d.child(
                            div()
                                .text_size(scaled(11.))
                                .text_color(pal.text_tertiary)
                                .child(t!("Unrated")),
                        )
                    })
                    .into_any_element(),
            ))
            .child(
                div()
                    .flex()
                    .items_start()
                    .py_1()
                    .child(div().pt_1().child(label(t!("Collections"))))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .flex_1()
                            .children(coll_chips)
                            .child(add_collection),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .py_1()
                    .child(div().pt_1().child(label(t!("Tags"))))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_1()
                            .flex_1()
                            .children(tag_chips)
                            .child(add_tag),
                    ),
            )
            .child(row(t!("PDF"), pdf_line))
            .child(div().h(px(14.)))
            .child(section_label(t!("CONTENT"), cx))
            .child(disclosure(
                "abstract-toggle",
                t!("Abstract"),
                abstract_open,
                cx.listener(|this, _, _, cx| {
                    this.abstract_open = !this.abstract_open;
                    cx.notify();
                }),
                cx,
            ))
            .when(abstract_open, |d| {
                d.child(
                    div().pl_3().child(
                        self.area_input(Field::Abstract)
                            .font_family(SERIF)
                            .text_size(scaled(13.5))
                            .line_height(scaled(22.))
                            .text_color(pal.text),
                    ),
                )
            })
            .child(disclosure(
                "notes-toggle",
                t!("Notes"),
                notes_open,
                cx.listener(|this, _, _, cx| {
                    this.notes_open = !this.notes_open;
                    cx.notify();
                }),
                cx,
            ))
            .when(notes_open, |d| {
                d.child(
                    div().pl_3().child(
                        self.area_input(Field::Note)
                            .text_size(scaled(13.))
                            .line_height(scaled(20.)),
                    ),
                )
            })
            .into_any_element()
    }

    fn render_annotations(&mut self, p: &Paper, cx: &mut Context<Self>) -> AnyElement {
        let pal = palette(cx);
        self.load_annotations(cx);
        let id = p.id;
        let ws = self.workspace.clone();
        let header = div()
            .flex()
            .flex_col()
            .gap_1()
            .pb_3()
            .border_b_1()
            .border_color(pal.separator)
            .child(
                div()
                    .font_family(SERIF)
                    .text_size(scaled(17.))
                    .font_weight(FontWeight::BOLD)
                    .line_height(scaled(23.))
                    .child(p.title.clone()),
            )
            .child(
                div()
                    .text_size(scaled(12.5))
                    .text_color(pal.text_secondary)
                    .child(p.authors_full()),
            );
        let refresh = Button::new("refresh-annotations")
            .ghost()
            .xsmall()
            .icon(icon("rotate-cw"))
            .label(t!("Refresh"))
            .on_click(move |_, _, cx| {
                if let Some(ws) = ws.upgrade() {
                    ws.update(cx, |ws, cx| ws.refresh_annotations(id, cx));
                }
            });
        let empty = |text: &'static str| {
            div()
                .py_6()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .text_color(pal.text_tertiary)
                .child(text)
        };
        let body: AnyElement = if p.pdf_path.is_none() {
            empty(t!("No PDF attached")).into_any_element()
        } else if self.annotations.is_empty() {
            empty(t!("No annotations found in this PDF"))
                .child(refresh)
                .into_any_element()
        } else {
            let cards: Vec<AnyElement> = self
                .annotations
                .iter()
                .enumerate()
                .map(|(i, (a, image))| {
                    let color = parse_hex(&a.color).unwrap_or(pal.text_tertiary);
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .py_3()
                        .border_b_1()
                        .border_color(pal.separator)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_size(scaled(12.))
                                .child(div().size(px(8.)).rounded_full().bg(color))
                                .child(
                                    div()
                                        .font_family(MONO)
                                        .text_color(pal.text)
                                        .child(crate::i18n::t(a.kind.label())),
                                )
                                .child(
                                    div()
                                        .font_family(MONO)
                                        .text_color(pal.text_tertiary)
                                        .child(tf!("– Page {page}", page = a.page_display())),
                                ),
                        )
                        .when(!a.text.is_empty(), |d| {
                            d.child(
                                div()
                                    .font_family(SERIF)
                                    .text_size(scaled(13.5))
                                    .line_height(scaled(22.))
                                    .child(a.text.clone()),
                            )
                        })
                        .when_some(image.clone(), |d, image| {
                            let aspect = png_aspect(image.bytes());
                            d.child(
                                div()
                                    .border_1()
                                    .border_color(color)
                                    .rounded(px(3.))
                                    .overflow_hidden()
                                    .child(
                                        img(image.clone())
                                            .w_full()
                                            .aspect_ratio(aspect)
                                            .id(("ann-img", i)),
                                    ),
                            )
                        })
                        .when(!a.comment.is_empty(), |d| {
                            d.child(
                                div()
                                    .pl_3()
                                    .text_size(scaled(13.))
                                    .line_height(scaled(20.))
                                    .text_color(pal.text)
                                    .child(a.comment.clone()),
                            )
                        })
                        .into_any_element()
                })
                .collect();
            div()
                .flex()
                .flex_col()
                .children(cards)
                .child(div().pt_2().child(refresh))
                .into_any_element()
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(header)
            .child(body)
            .into_any_element()
    }

    fn render_multi(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let pal = palette(cx);
        let n = self.target.len();
        let ids = self.target.clone();
        let library = self.library.clone();
        let ws = self.workspace.clone();
        div()
            .pt_10()
            .flex()
            .flex_col()
            .items_center()
            .gap_3()
            .text_color(pal.text_secondary)
            .child(icon("files").size(px(36.)).text_color(pal.text_tertiary))
            .child(tf!("{n} papers selected", n = n))
            .child(
                Rating::new("multi-rating")
                    .color(pal.star)
                    .max(5)
                    .value(0)
                    .on_click({
                        let ids = ids.clone();
                        move |v, _, cx| {
                            let ids = ids.clone();
                            let v = *v as u8;
                            library.update(cx, |l, cx| {
                                l.mutate(cx, |s| s.set_rating(&ids, v));
                            });
                        }
                    }),
            )
            .child(
                Button::new("multi-refresh")
                    .small()
                    .label(t!("Refresh Metadata"))
                    .on_click(move |_, window, cx| {
                        if let Some(ws) = ws.upgrade() {
                            ws.update(cx, |ws, cx| ws.refresh_metadata(ids.clone(), window, cx));
                        }
                    }),
            )
            .into_any_element()
    }
}

fn disclosure(
    id: &'static str,
    title: &'static str,
    open: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let pal = palette(cx);
    div()
        .id(id)
        .flex()
        .items_center()
        .gap_1()
        .py_1()
        .cursor_pointer()
        .text_size(scaled(13.))
        .font_weight(FontWeight::MEDIUM)
        .child(
            icon(if open {
                "chevron-down"
            } else {
                "chevron-right"
            })
            .size(px(12.))
            .text_color(pal.text_secondary),
        )
        .child(title)
        .on_click(on_click)
}

fn value_of(p: &Paper, f: Field) -> String {
    match f {
        Field::Title => p.title.clone(),
        Field::Authors => p.authors_full(),
        Field::Year => p.year.map(|y| y.to_string()).unwrap_or_default(),
        Field::Journal => p.journal.clone(),
        Field::Doi => p.doi.clone(),
        Field::Volume => p.volume.clone(),
        Field::Issue => p.issue.clone(),
        Field::Pages => p.pages.clone(),
        Field::Isbn => p.isbn.clone(),
        Field::Citekey => p.citekey.clone(),
        Field::Abstract => p.abstract_text.clone(),
        Field::Note => p.note.clone(),
    }
}

impl Render for Inspector {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = palette(cx);
        if self.language != crate::i18n::revision() {
            self.language = crate::i18n::revision();
            for (field, state) in &self.fields {
                let text = field.placeholder();
                match state {
                    FieldState::Line(s) => {
                        s.update(cx, |s, cx| s.set_placeholder(text, window, cx))
                    }
                    FieldState::Area(s) => {
                        s.update(cx, |s, cx| s.set_placeholder(text, window, cx))
                    }
                }
            }
        }
        self.sync(window, cx);
        let paper = self.paper(cx);
        let tab = self.tab;
        let tabs = div().flex().px_5().children(
            [t!("Metadata"), t!("Annotations")]
                .into_iter()
                .enumerate()
                .map(|(i, name)| {
                    let active = i == tab;
                    div()
                        .id(("inspector-tab", i))
                        .flex_1()
                        .flex()
                        .justify_center()
                        .py_2()
                        .cursor_pointer()
                        .text_size(scaled(13.))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active { pal.text } else { pal.text_secondary })
                        .border_b_2()
                        .border_color(if active {
                            pal.accent
                        } else {
                            gpui::transparent_black()
                        })
                        .child(name)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.tab = i;
                            cx.notify();
                        }))
                }),
        );
        let body: AnyElement = match (&paper, self.target.len()) {
            (Some(p), _) if tab == 0 => self.render_metadata(p, window, cx),
            (Some(p), _) => self.render_annotations(p, cx),
            (None, n) if n > 1 => self.render_multi(cx),
            _ => div()
                .pt_16()
                .flex()
                .justify_center()
                .text_color(pal.text_tertiary)
                .child(t!("No Selection"))
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(pal.inspector)
            .border_l_1()
            .border_color(pal.separator)
            .child(
                div()
                    .h(px(52.))
                    .flex_none()
                    .window_control_area(gpui::WindowControlArea::Drag),
            )
            .child(tabs)
            .child(
                div()
                    .id("inspector-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_5()
                    .pt_4()
                    .pb_8()
                    .child(body),
            )
    }
}

/// Width over height, read from a PNG header.
fn png_aspect(png: &[u8]) -> f32 {
    if png.len() < 24 {
        return 1.5;
    }
    let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]) as f32;
    let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]) as f32;
    if h > 0. { w / h } else { 1.5 }
}
