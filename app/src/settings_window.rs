//! The Settings window: General, Template, Citation & Export, AI, Backup.

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Bounds, ClipboardItem, Context, Entity, FontWeight, Global,
    InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled,
    Subscription, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, div, point,
    px, size,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::checkbox::Checkbox;
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::switch::Switch;
use gpui_component::{Disableable, Root, Sizable};
use trellis_core::ai::{self, SkillStatus};
use trellis_core::settings::{Appearance, ExportFormat, OrganizeMode, OrganizeScheme, Settings};
use trellis_core::template;

use crate::library::Library;
use crate::theme::{MONO, palette};
use crate::util::{confirm, icon, notify, notify_error};

struct SettingsWindow(WindowHandle<Root>);

impl Global for SettingsWindow {}

pub fn open(cx: &mut App) {
    let existing = cx.try_global::<SettingsWindow>().map(|s| s.0);
    if let Some(handle) = existing
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some("Trellis Settings".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(14.), px(14.))),
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(820.), px(640.)),
            cx,
        ))),
        window_min_size: Some(size(px(680.), px(480.))),
        ..Default::default()
    };
    let handle = cx.open_window(options, |window, cx| {
        let view = cx.new(|cx| SettingsView::new(window, cx));
        cx.new(|cx| Root::new(view, window, cx))
    });
    match handle {
        Ok(h) => cx.set_global(SettingsWindow(h)),
        Err(e) => tracing::warn!("could not open settings: {e}"),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    General,
    Template,
    Citation,
    Ai,
    Backup,
}

/// The `trellis` CLI beside the running app; it also serves MCP.
fn cli_path() -> std::path::PathBuf {
    std::env::current_exe()
        .map(|exe| ai::cli_beside(&exe))
        .unwrap_or_else(|_| "trellis".into())
}

pub struct SettingsView {
    library: Entity<Library>,
    section: Section,
    meta_tpl: Entity<TextareaState>,
    ann_tpl: Entity<TextareaState>,
    rename_tpl: Entity<InputState>,
    citekey: Entity<InputState>,
    template_error: Option<String>,
    _subs: Vec<Subscription>,
}

impl SettingsView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let library = Library::global(cx);
        let s = library.read(cx).store.settings.clone();
        let meta_tpl = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(14)
                .default_value(s.templates.metadata.clone())
        });
        let ann_tpl = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(6)
                .default_value(s.templates.annotation.clone())
        });
        let rename_tpl = cx
            .new(|cx| InputState::new(window, cx).default_value(s.general.rename_template.clone()));
        let citekey = cx.new(|cx| {
            InputState::new(window, cx).default_value(s.citation.citekey_pattern.clone())
        });

        let subs = vec![
            cx.subscribe_in(&meta_tpl, window, |this, input, ev: &InputEvent, _, cx| {
                let text = input.read(cx).value().to_string();
                this.edit_template(true, text, matches!(ev, InputEvent::Blur), cx);
            }),
            cx.subscribe_in(&ann_tpl, window, |this, input, ev: &InputEvent, _, cx| {
                let text = input.read(cx).value().to_string();
                this.edit_template(false, text, matches!(ev, InputEvent::Blur), cx);
            }),
            cx.subscribe_in(
                &rename_tpl,
                window,
                |this, input, ev: &InputEvent, _, cx| {
                    let text = input.read(cx).value().to_string();
                    let save = matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. });
                    this.update(cx, save, |s| s.general.rename_template = text.clone());
                },
            ),
            cx.subscribe_in(&citekey, window, |this, input, ev: &InputEvent, _, cx| {
                let text = input.read(cx).value().to_string();
                let save = matches!(ev, InputEvent::Blur | InputEvent::PressEnter { .. });
                if !text.trim().is_empty() {
                    this.update(cx, save, |s| {
                        s.citation.citekey_pattern = text.trim().to_string()
                    });
                }
            }),
            cx.observe(&library, |_, _, cx| cx.notify()),
        ];
        Self {
            library,
            section: Section::General,
            meta_tpl,
            ann_tpl,
            rename_tpl,
            citekey,
            template_error: None,
            _subs: subs,
        }
    }

    fn settings(&self, cx: &App) -> Settings {
        self.library.read(cx).store.settings.clone()
    }

    /// Changes a setting; `save` also writes the file.
    fn update(&mut self, cx: &mut Context<Self>, save: bool, f: impl FnOnce(&mut Settings)) {
        self.library.update(cx, |l, cx| {
            f(&mut l.store.settings);
            if save {
                l.save_settings(cx);
            } else {
                cx.notify();
            }
        });
    }

    fn edit_template(&mut self, metadata: bool, text: String, save: bool, cx: &mut Context<Self>) {
        match template::Template::parse(&text) {
            Ok(_) => {
                self.template_error = None;
                self.update(cx, save, |s| {
                    if metadata {
                        s.templates.metadata = text;
                    } else {
                        s.templates.annotation = text;
                    }
                });
            }
            Err(e) => {
                self.template_error = Some(e.0);
                cx.notify();
            }
        }
    }

    fn nav(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let items = [
            (Section::General, "settings", "General"),
            (Section::Template, "file-text", "Template"),
            (Section::Citation, "quote", "Citation & Export"),
            (Section::Ai, "sparkles", "AI"),
            (Section::Backup, "archive", "Backup"),
        ];
        div().w(px(200.)).h_full().p_2().child(
            div()
                .size_full()
                .rounded(px(12.))
                .bg(p.sidebar)
                .pt(px(44.))
                .px_2()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(items.into_iter().map(|(section, ic, label)| {
                    let active = self.section == section;
                    div()
                        .id(label)
                        .h(px(30.))
                        .px_2()
                        .rounded(px(7.))
                        .flex()
                        .items_center()
                        .gap_2()
                        .when(active, |d| {
                            d.bg(p.sidebar_item_active).text_color(p.accent_text)
                        })
                        .when(!active, |d| d.hover(|s| s.bg(p.hover)))
                        .child(icon(ic).size(px(15.)))
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.section = section;
                            cx.notify();
                        }))
                })),
        )
    }

    fn heading(&self, title: &str, subtitle: &str, cx: &App) -> AnyElement {
        let p = palette(cx);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .pb_2()
            .child(
                div()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.to_string()),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(p.text_secondary)
                    .child(subtitle.to_string()),
            )
            .into_any_element()
    }

    fn group(&self, title: &str, cx: &App) -> gpui::Div {
        let p = palette(cx);
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(10.))
            .border_1()
            .border_color(p.separator)
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.to_string()),
            )
    }

    fn row(&self, label: &str, control: impl IntoElement, cx: &App) -> AnyElement {
        let p = palette(cx);
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(p.text)
                    .child(label.to_string()),
            )
            .child(control)
            .into_any_element()
    }

    fn segmented<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        options: &[(T, &'static str)],
        current: T,
        cx: &mut Context<Self>,
        on: fn(&mut Settings, T),
    ) -> AnyElement {
        let p = palette(cx);
        div()
            .flex()
            .p(px(2.))
            .rounded(px(7.))
            .bg(p.chip)
            .children(options.iter().enumerate().map(|(i, (value, label))| {
                let value = *value;
                let active = value == current;
                div()
                    .id((id, i))
                    .px_3()
                    .py(px(3.))
                    .rounded(px(5.))
                    .text_size(px(12.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(p.content).shadow_sm())
                    .child(*label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.update(cx, true, |s| on(s, value));
                        let appearance = this.settings(cx).general.appearance;
                        crate::theme::apply(appearance, Some(window), cx);
                    }))
            }))
            .into_any_element()
    }

    fn general(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let s = self.settings(cx);
        let g = s.general.clone();
        let reader = g
            .pdf_reader
            .as_ref()
            .and_then(|r| r.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "Trellis".into());
        let folder = g
            .organize_dir
            .as_ref()
            .map(|d| d.display().to_string())
            .unwrap_or_else(|| "Not set".into());
        let preview = {
            let lib = &self.library.read(cx).store.lib;
            lib.papers
                .first()
                .map(|paper| trellis_core::files::rename_filename(&g.rename_template, paper))
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.heading("General", "Reading, appearance and where PDFs live.", cx))
            .child(
                self.group("Reading", cx)
                    .child(self.row(
                        "PDF reader",
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_size(px(12.)).text_color(p.text_secondary).child(reader))
                            .child(Button::new("choose-reader").small().label("Choose…").on_click(cx.listener(
                                |_this, _, _, cx| {
                                    let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
                                        files: true,
                                        directories: false,
                                        multiple: false,
                                        prompt: Some("Choose Reader".into()),
                                    });
                                    cx.spawn(async move |this, cx| {
                                        if let Ok(Ok(Some(paths))) = rx.await
                                            && let Some(app) = paths.into_iter().next()
                                        {
                                            this.update(cx, |this, cx| {
                                                this.update(cx, true, |s| s.general.pdf_reader = Some(app));
                                            })
                                            .ok();
                                        }
                                    })
                                    .detach();
                                },
                            )))
                            .when(g.pdf_reader.is_some(), |d| {
                                d.child(Button::new("default-reader").small().ghost().label("Use Default").on_click(
                                    cx.listener(|this, _, _, cx| this.update(cx, true, |s| s.general.pdf_reader = None)),
                                ))
                            }),
                        cx,
                    ))
                    .child(self.row(
                        "Appearance",
                        self.segmented(
                            "appearance",
                            &[(Appearance::System, "System"), (Appearance::Light, "Light"), (Appearance::Dark, "Dark")],
                            g.appearance,
                            cx,
                            |s, v| s.general.appearance = v,
                        ),
                        cx,
                    )),
            )
            .child(
                self.group("Organize PDFs", cx)
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text_secondary)
                            .child("Copy or move linked PDFs into one folder — an iCloud Drive or Dropbox folder syncs them — sorted into subfolders."),
                    )
                    .child(self.row(
                        "Folder",
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .max_w(px(300.))
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .whitespace_nowrap()
                                    .text_size(px(12.))
                                    .text_color(p.text_secondary)
                                    .child(folder),
                            )
                            .child(Button::new("choose-folder").small().label("Choose…").on_click(cx.listener(
                                |_this, _, _, cx| {
                                    let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
                                        files: false,
                                        directories: true,
                                        multiple: false,
                                        prompt: Some("Use Folder".into()),
                                    });
                                    cx.spawn(async move |this, cx| {
                                        if let Ok(Ok(Some(paths))) = rx.await
                                            && let Some(dir) = paths.into_iter().next()
                                        {
                                            this.update(cx, |this, cx| {
                                                this.update(cx, true, |s| s.general.organize_dir = Some(dir));
                                            })
                                            .ok();
                                        }
                                    })
                                    .detach();
                                },
                            ))),
                        cx,
                    ))
                    .child(self.row(
                        "Method",
                        self.segmented(
                            "organize-mode",
                            &[(OrganizeMode::Copy, "Copy"), (OrganizeMode::Move, "Move")],
                            g.organize_mode,
                            cx,
                            |s, v| s.general.organize_mode = v,
                        ),
                        cx,
                    ))
                    .child(self.row(
                        "Subfolders",
                        {
                            let library = self.library.clone();
                            Button::new("organize-scheme")
                                .small()
                                .label(g.organize_scheme.label())
                                .dropdown_menu(move |mut menu, _, _| {
                                    for scheme in OrganizeScheme::ALL {
                                        let library = library.clone();
                                        menu = menu.item(PopupMenuItem::new(scheme.label()).on_click(move |_, _, cx| {
                                            library.update(cx, |l, cx| {
                                                l.store.settings.general.organize_scheme = scheme;
                                                l.save_settings(cx);
                                            });
                                        }));
                                    }
                                    menu
                                })
                        },
                        cx,
                    ))
                    .child(self.row(
                        "Organize automatically on import",
                        Switch::new("organize-on-import")
                            .checked(g.organize_on_import)
                            .on_click({
                                let library = self.library.clone();
                                move |v, _, cx| {
                                    let v = *v;
                                    library.update(cx, |l, cx| {
                                        l.store.settings.general.organize_on_import = v;
                                        l.save_settings(cx);
                                    })
                                }
                            }),
                        cx,
                    )),
            )
            .child(
                self.group("Rename PDFs", cx)
                    .child(self.row(
                        "Rename automatically on import",
                        Switch::new("rename-on-import")
                            .checked(g.rename_on_import)
                            .on_click({
                                let library = self.library.clone();
                                move |v, _, cx| {
                                    let v = *v;
                                    library.update(cx, |l, cx| {
                                        l.store.settings.general.rename_on_import = v;
                                        l.save_settings(cx);
                                    })
                                }
                            }),
                        cx,
                    ))
                    .child(self.row("Name template", div().w(px(300.)).child(Input::new(&self.rename_tpl).small()), cx))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.text_tertiary)
                            .child("{auth} {year} {title} {fulltitle} {citekey} {journal}"),
                    )
                    .when_some(preview, |d, preview| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .text_color(p.text_secondary)
                                .child(format!("Example: {preview}")),
                        )
                    }),
            )
            .child(
                self.group("Deleting", cx).child(self.row(
                    "Also trash the PDF when deleting a paper (default)",
                    Switch::new("delete-pdf")
                        .checked(g.delete_pdf_with_paper)
                        .on_click({
                            let library = self.library.clone();
                            move |v, _, cx| {
                                let v = *v;
                                library.update(cx, |l, cx| {
                                    l.store.settings.general.delete_pdf_with_paper = v;
                                    l.save_settings(cx);
                                })
                            }
                        }),
                    cx,
                )),
            )
            .into_any_element()
    }

    fn template(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let preview = {
            let store = &self.library.read(cx).store;
            store.lib.papers.first().map(|paper| {
                let anns = store.annotations(paper.id);
                trellis_core::export::render(
                    paper,
                    &store.lib,
                    &anns,
                    &store.settings,
                    true,
                    trellis_core::export::Images::Omit,
                )
                .map(|r| r.markdown)
                .unwrap_or_else(|e| e.0)
            })
        };
        let reset = |id: &'static str, state: Entity<TextareaState>, default: &'static str| {
            Button::new(id)
                .ghost()
                .xsmall()
                .icon(icon("rotate-ccw"))
                .tooltip("Reset to Default")
                .on_click(move |_, window, cx| {
                    state.update(cx, |s, cx| s.set_value(default, window, cx));
                })
        };
        let _ = window;
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.heading("Template", "Customize the export template used across Trellis.", cx))
            .child(
                self.group("Template Body", cx)
                    .child(
                        div()
                            .relative()
                            .font_family(MONO)
                            .text_size(px(12.))
                            .child(Textarea::new(&self.meta_tpl))
                            .child(
                                div()
                                    .absolute()
                                    .top_1()
                                    .right_1()
                                    .child(reset("reset-meta", self.meta_tpl.clone(), template::DEFAULT_METADATA_TEMPLATE)),
                            ),
                    ),
            )
            .child(
                self.group("Annotation Template", cx)
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text_secondary)
                            .child("How each PDF annotation is rendered in detailed exports."),
                    )
                    .child(
                        div()
                            .relative()
                            .font_family(MONO)
                            .text_size(px(12.))
                            .child(Textarea::new(&self.ann_tpl))
                            .child(
                                div()
                                    .absolute()
                                    .top_1()
                                    .right_1()
                                    .child(reset("reset-ann", self.ann_tpl.clone(), template::DEFAULT_ANNOTATION_TEMPLATE)),
                            ),
                    ),
            )
            .when_some(self.template_error.clone(), |d, e| {
                d.child(div().text_size(px(12.)).text_color(gpui::red()).child(e))
            })
            .child(
                self.group("Variables", cx)
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text_secondary)
                            .child("{{variable}} substitutes; {{#variable}}…{{/variable}} renders only when it has a value; {{^variable}}…{{/variable}} only when it is empty."),
                    )
                    .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).child("Metadata template"))
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(px(11.))
                            .text_color(p.text_secondary)
                            .child(template::METADATA_VARIABLES.join(", ")),
                    )
                    .child(div().text_size(px(11.)).font_weight(FontWeight::SEMIBOLD).child("Annotation template"))
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(px(11.))
                            .text_color(p.text_secondary)
                            .child(template::ANNOTATION_VARIABLES.join(", ")),
                    ),
            )
            .when_some(preview, |d, preview| {
                d.child(
                    self.group("Preview", cx).child(
                        div()
                            .font_family(MONO)
                            .text_size(px(11.))
                            .text_color(p.text_secondary)
                            .whitespace_normal()
                            .child(preview),
                    ),
                )
            })
            .into_any_element()
    }

    fn citation(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let s = self.settings(cx);
        let c = s.citation.clone();
        let example = {
            let lib = &self.library.read(cx).store.lib;
            lib.papers
                .first()
                .map(|paper| trellis_core::citekey::expand(&c.citekey_pattern, paper))
        };
        let fields = c.bibtex_fields.clone();
        let library = self.library.clone();
        let check =
            move |id: &'static str,
                  label: &'static str,
                  value: bool,
                  set: fn(&mut trellis_core::bibtex::ExportFields, bool)| {
                let library = library.clone();
                Checkbox::new(id)
                    .label(label)
                    .checked(value)
                    .on_click(move |v, _, cx| {
                        let v = *v;
                        library.update(cx, |l, cx| {
                            set(&mut l.store.settings.citation.bibtex_fields, v);
                            l.save_settings(cx);
                        });
                    })
            };
        let pattern_menu = {
            let citekey = self.citekey.clone();
            Button::new("citekey-presets")
                .small()
                .label("Presets")
                .dropdown_menu(move |mut menu, _, _| {
                    for pattern in trellis_core::citekey::PATTERNS {
                        let citekey = citekey.clone();
                        menu = menu.item(PopupMenuItem::new(pattern).on_click(
                            move |_, window, cx| {
                                citekey.update(cx, |s, cx| s.set_value(pattern, window, cx));
                                Library::global(cx).update(cx, |l, cx| {
                                    l.store.settings.citation.citekey_pattern = pattern.to_string();
                                    l.save_settings(cx);
                                });
                            },
                        ));
                    }
                    menu
                })
        };
        let cli = cli_path().display().to_string();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.heading("Citation & Export", "Citekeys, BibTeX fields and note export.", cx))
            .child(
                self.group("Citekeys", cx)
                    .child(self.row(
                        "Pattern",
                        div()
                            .flex()
                            .gap_2()
                            .child(div().w(px(220.)).font_family(MONO).child(Input::new(&self.citekey).small()))
                            .child(pattern_menu),
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.text_tertiary)
                            .child("{auth} {Auth} {AUTH} {year} {shortyear} {title} {Title}"),
                    )
                    .when_some(example, |d, ex| {
                        d.child(div().text_size(px(11.)).text_color(p.text_secondary).child(format!("Example: {ex}")))
                    })
                    .child(self.row(
                        "Assign citekeys to new papers",
                        Switch::new("auto-citekey").checked(c.auto_citekey).on_click({
                            let library = self.library.clone();
                            move |v, _, cx| {
                                let v = *v;
                                library.update(cx, |l, cx| {
                                    l.store.settings.citation.auto_citekey = v;
                                    l.save_settings(cx);
                                })
                            }
                        }),
                        cx,
                    )),
            )
            .child(
                self.group("BibTeX Fields", cx).child(
                    div()
                        .grid()
                        .grid_cols(2)
                        .gap_2()
                        .child(check("f-doi", "DOI", fields.doi, |f, v| f.doi = v))
                        .child(check("f-url", "URL", fields.url, |f, v| f.url = v))
                        .child(check("f-isbn", "ISBN", fields.isbn, |f, v| f.isbn = v))
                        .child(check("f-eprint", "arXiv eprint", fields.eprint, |f, v| f.eprint = v))
                        .child(check("f-abstract", "Abstract", fields.abstract_text, |f, v| f.abstract_text = v))
                        .child(check("f-note", "Notes", fields.note, |f, v| f.note = v))
                        .child(check("f-keywords", "Tags as keywords", fields.keywords, |f, v| f.keywords = v))
                        .child(check("f-file", "PDF path (file)", fields.file, |f, v| f.file = v)),
                ),
            )
            .child(
                self.group("Note Export", cx)
                    .child(self.row(
                        "Format",
                        self.segmented(
                            "export-format",
                            &[
                                (ExportFormat::Auto, "Automatic"),
                                (ExportFormat::Markdown, "Markdown"),
                                (ExportFormat::TextBundle, "TextBundle"),
                            ],
                            c.export_format,
                            cx,
                            |s, v| s.citation.export_format = v,
                        ),
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(p.text_tertiary)
                            .child("Automatic writes .textbundle when a note carries annotation images, .md otherwise."),
                    )
                    .child(self.row(
                        "Include annotations",
                        Switch::new("include-annotations").checked(c.include_annotations).on_click({
                            let library = self.library.clone();
                            move |v, _, cx| {
                                let v = *v;
                                library.update(cx, |l, cx| {
                                    l.store.settings.citation.include_annotations = v;
                                    l.save_settings(cx);
                                })
                            }
                        }),
                        cx,
                    )),
            )
            .child(
                self.group("Automation", cx)
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text_secondary)
                            .child("Shortcuts and scripts can render papers with your template through the command-line tool, and open papers with trellis:// links."),
                    )
                    .child(div().font_family(MONO).text_size(px(11.)).child(format!("{cli} pick --annotations")))
                    .child(div().font_family(MONO).text_size(px(11.)).child(format!("{cli} render --citekey vaswani:2017")))
                    .child(div().font_family(MONO).text_size(px(11.)).child("open trellis://paper/<id>")),
            )
            .into_any_element()
    }

    /// Monospaced text the user copies into another app, with a Copy button.
    fn copyable(&self, id: &'static str, text: String, cx: &App) -> AnyElement {
        let p = palette(cx);
        let copied = text.clone();
        div()
            .flex()
            .items_start()
            .gap_2()
            .p_2()
            .rounded(px(7.))
            .bg(p.chip)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(MONO)
                    .text_size(px(11.))
                    .whitespace_normal()
                    .child(text),
            )
            .child(
                Button::new(id)
                    .xsmall()
                    .ghost()
                    .icon(icon("copy"))
                    .tooltip("Copy")
                    .on_click(move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                        notify(window, cx, "Copied");
                    }),
            )
            .into_any_element()
    }

    fn note(&self, text: &'static str, cx: &App) -> AnyElement {
        div()
            .text_size(px(12.))
            .text_color(palette(cx).text_secondary)
            .child(text)
            .into_any_element()
    }

    fn label(&self, text: &'static str) -> AnyElement {
        div()
            .pt_1()
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .child(text)
            .into_any_element()
    }

    fn ai(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let cli = cli_path();
        let allow = self.settings(cx).ai.allow_changes;
        let skill_dir = ai::claude_code_skill_dir();
        let status = skill_dir
            .as_ref()
            .map_or(SkillStatus::NotInstalled, |d| ai::skill_status(d, &cli));
        let (status_text, install_label) = match status {
            SkillStatus::NotInstalled => ("Not installed", "Install"),
            SkillStatus::Different => ("Installed from another version", "Update"),
            SkillStatus::Current => ("Installed", "Reinstall"),
        };
        let cli_missing = !cli.exists();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.heading(
                "AI",
                "Let Claude, ChatGPT, Cursor and other AI assistants search, read and cite your library.",
                cx,
            ))
            .when(cli_missing, |d| {
                d.child(
                    div()
                        .text_size(px(12.))
                        .text_color(gpui::red())
                        .child(format!(
                            "The trellis command-line tool is missing from {}. Reinstall Trellis, or build it with cargo build -p trellis-cli.",
                            cli.parent().map(|d| d.display().to_string()).unwrap_or_default()
                        )),
                )
            })
            .child(
                self.group("Access", cx)
                    .child(self.row(
                        "Let assistants change the library",
                        Switch::new("ai-allow-changes").checked(allow).on_click({
                            let library = self.library.clone();
                            move |v, _, cx| {
                                let v = *v;
                                library.update(cx, |l, cx| {
                                    l.store.settings.ai.allow_changes = v;
                                    l.save_settings(cx);
                                })
                            }
                        }),
                        cx,
                    ))
                    .child(self.note(
                        "Assistants can always search, read and cite. With this on they can also write paper notes, tag and file papers, and add papers by DOI, arXiv id or ISBN. They can never delete anything.",
                        cx,
                    )),
            )
            .child(
                self.group("Connect with MCP", cx)
                    .child(self.note(
                        "Trellis serves your library to assistants over the Model Context Protocol. Add it once to each assistant you use; Trellis doesn't need to be running.",
                        cx,
                    ))
                    .child(self.label("Claude Code — run in a terminal"))
                    .child(self.copyable("copy-claude-code", ai::claude_code_command(&cli), cx))
                    .child(self.label("Codex — run in a terminal"))
                    .child(self.copyable("copy-codex", ai::codex_command(&cli), cx))
                    .child(self.label("Claude Desktop, Cursor and other apps"))
                    .child(self.note(
                        "Add this to the app's MCP configuration. In Claude Desktop: Settings → Developer → Edit Config, then restart Claude.",
                        cx,
                    ))
                    .child(self.copyable("copy-config", ai::mcp_config(&cli), cx)),
            )
            .child(
                self.group("Skill", cx)
                    .child(self.note(
                        "The Trellis skill teaches Claude how to work with your library: search before answering, cite with your citekeys, ground summaries in page numbers, and write literature reviews and reading notes.",
                        cx,
                    ))
                    .child(self.row(
                        "Claude Code",
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(p.text_secondary)
                                    .child(status_text),
                            )
                            .child(
                                Button::new("install-skill")
                                    .small()
                                    .label(install_label)
                                    .disabled(skill_dir.is_none())
                                    .on_click(cx.listener({
                                        let cli = cli.clone();
                                        move |_, _, window, cx| {
                                            let Some(dir) = ai::claude_code_skill_dir() else {
                                                return;
                                            };
                                            match ai::install_skill(&dir, &cli) {
                                                Ok(()) => notify(
                                                    window,
                                                    cx,
                                                    format!("Installed the skill in {}", dir.display()),
                                                ),
                                                Err(e) => notify_error(
                                                    window,
                                                    cx,
                                                    format!("Couldn’t install the skill: {e}"),
                                                ),
                                            }
                                            cx.notify();
                                        }
                                    })),
                            ),
                        cx,
                    ))
                    .child(self.row(
                        "Claude app",
                        Button::new("save-skill")
                            .small()
                            .label("Save Skill ZIP…")
                            .on_click(cx.listener(|this, _, window, cx| this.save_skill_zip(window, cx))),
                        cx,
                    ))
                    .child(self.note(
                        "For Claude on the web, desktop and mobile: upload the ZIP in Claude → Settings → Capabilities → Skills.",
                        cx,
                    )),
            )
            .into_any_element()
    }

    fn save_skill_zip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = dirs_downloads();
        let rx = cx.prompt_for_new_path(&dir, Some("trellis-skill.zip"));
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            cx.update(|window, cx| match ai::write_skill_zip(&path, &cli_path()) {
                Ok(()) => cx.reveal_path(&path),
                Err(e) => notify_error(window, cx, format!("Couldn’t save the skill: {e}")),
            })
            .ok();
        })
        .detach();
    }

    fn backup(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let dir = self.library.read(cx).store.dir.clone();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.heading("Backup", "Keep your library safe, or bring one in from Zotero.", cx))
            .child(
                self.group("Backup & Restore", cx)
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text_secondary)
                            .child("A backup holds the library database and settings. Linked PDFs are not included."),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(Button::new("backup").small().label("Back Up Library…").on_click(cx.listener(
                                |this, _, window, cx| this.create_backup(window, cx),
                            )))
                            .child(Button::new("restore").small().label("Restore from Backup…").on_click(cx.listener(
                                |this, _, window, cx| this.restore_backup(window, cx),
                            ))),
                    ),
            )
            .child(
                self.group("Import from External Sources", cx)
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text_secondary)
                            .child("Zotero: select the folder containing your zotero.sqlite file. Items, collections (up to three levels), tags and PDF attachments are imported."),
                    )
                    .child(Button::new("zotero").small().label("Import from Zotero…").on_click(cx.listener(
                        |this, _, window, cx| this.import_zotero(window, cx),
                    ))),
            )
            .child(
                self.group("Library Location", cx).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().font_family(MONO).text_size(px(11.)).text_color(p.text_secondary).child(dir.display().to_string()))
                        .child(Button::new("reveal-lib").small().ghost().label("Show in Finder").on_click(move |_, _, cx| {
                            cx.reveal_path(&dir.join("library.sqlite"))
                        })),
                ),
            )
            .into_any_element()
    }

    fn create_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = format!(
            "Trellis Backup {}.zip",
            chrono::Local::now().format("%Y-%m-%d")
        );
        let home = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_default();
        let rx = cx.prompt_for_new_path(&home, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            this.update_in(cx, |this, window, cx| {
                let result = trellis_core::backup::create(&this.library.read(cx).store, &path);
                match result {
                    Ok(m) => notify(window, cx, format!("Backed up {} papers", m.papers)),
                    Err(e) => notify_error(window, cx, e.to_string()),
                }
            })
            .ok();
        })
        .detach();
    }

    fn restore_backup(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Restore".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                let library = this.library.clone();
                confirm(
                    window,
                    cx,
                    "Restore this backup?",
                    "Your current library is replaced by the backup. This cannot be undone.",
                    "Restore",
                    None,
                    move |_, window, cx| {
                        let result = library.update(cx, |l, cx| {
                            let r = trellis_core::backup::restore(&mut l.store, &path);
                            cx.notify();
                            r
                        });
                        match result {
                            Ok(m) => {
                                let appearance = library.read(cx).store.settings.general.appearance;
                                crate::theme::apply(appearance, Some(window), cx);
                                notify(window, cx, format!("Restored {} papers", m.papers));
                            }
                            Err(e) => notify_error(window, cx, e.to_string()),
                        }
                    },
                );
            })
            .ok();
        })
        .detach();
    }

    fn import_zotero(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Import".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(dir) = paths.into_iter().next() else { return };
            this.update_in(cx, |this, window, cx| {
                let result = this.library.update(cx, |l, cx| {
                    let r = trellis_core::zotero::import(&mut l.store, &dir);
                    cx.notify();
                    r
                });
                match result {
                    Ok(s) => notify(
                        window,
                        cx,
                        format!(
                            "Imported {} papers ({} with PDFs) and {} collections; skipped {} duplicates",
                            s.added, s.with_pdf, s.collections, s.skipped
                        ),
                    ),
                    Err(e) => notify_error(window, cx, e.to_string()),
                }
            })
            .ok();
        })
        .detach();
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let body = match self.section {
            Section::General => self.general(cx),
            Section::Template => self.template(window, cx),
            Section::Citation => self.citation(cx),
            Section::Ai => self.ai(cx),
            Section::Backup => self.backup(cx),
        };
        div()
            .size_full()
            .flex()
            .bg(p.window)
            .text_color(p.text)
            .text_size(px(13.))
            .child(self.nav(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(44.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .px_6()
                            .window_control_area(gpui::WindowControlArea::Drag)
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.text_secondary)
                            .child("Trellis Settings"),
                    )
                    .child(
                        div()
                            .id("settings-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px_6()
                            .pb_8()
                            .child(div().w_full().max_w(px(640.)).child(body)),
                    ),
            )
    }
}

/// Downloads, else home: where a saved skill is easy to find again.
fn dirs_downloads() -> std::path::PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(std::path::PathBuf::from)
        .unwrap_or_default();
    let downloads = home.join("Downloads");
    if downloads.is_dir() { downloads } else { home }
}
