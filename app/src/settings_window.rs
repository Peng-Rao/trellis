//! The Settings window: General, Template, Citation & Export, AI, Sync, Backup.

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
use trellis_core::ai;
use trellis_core::settings::{Appearance, ExportFormat, OrganizeMode, OrganizeScheme, Settings};
use trellis_core::settings::{DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE};
use trellis_core::template;

use crate::library::Library;
use crate::sync::SyncState;
use crate::theme::{MONO, palette, scaled};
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
            title: Some(t!("Trellis Settings").into()),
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
    let opening = cx.open_window(options, |window, cx| {
        let view = cx.new(|cx| SettingsView::new(window, cx));
        cx.new(|cx| Root::new(view, window, cx))
    });
    cx.spawn(async move |cx| match opening.await {
        Ok(h) => cx.update(|cx| cx.set_global(SettingsWindow(h))),
        Err(e) => tracing::warn!("could not open settings: {e}"),
    })
    .detach();
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    General,
    Template,
    Citation,
    Ai,
    Sync,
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
            cx.observe(&SyncState::global(cx), |_, _, cx| cx.notify()),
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
            (Section::General, "settings", t!("General")),
            (Section::Template, "file-text", t!("Template")),
            (Section::Citation, "quote", t!("Citation & Export")),
            (Section::Ai, "sparkles", t!("AI")),
            (Section::Sync, "cloud-sync", t!("Sync")),
            (Section::Backup, "archive", t!("Backup")),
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
                    .text_size(scaled(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.to_string()),
            )
            .child(
                div()
                    .text_size(scaled(12.))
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
                    .text_size(scaled(13.))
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
                    .text_size(scaled(13.))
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
                    .text_size(scaled(12.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(p.content).shadow_sm())
                    .child(*label)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.update(cx, true, |s| on(s, value));
                        crate::theme::reapply(window, cx);
                    }))
            }))
            .into_any_element()
    }

    /// The interface language: the system's, or one Trellis is translated into.
    fn language_menu(&self, current: &str) -> AnyElement {
        let library = self.library.clone();
        let current = current.to_string();
        let label = crate::i18n::LANGUAGES
            .iter()
            .find(|l| l.code == current)
            .map_or(t!("System"), |l| l.name);
        Button::new("language")
            .small()
            .label(label)
            .dropdown_menu(move |mut menu, _, _| {
                let options = std::iter::once(("system", t!("System")))
                    .chain(crate::i18n::LANGUAGES.iter().map(|l| (l.code, l.name)));
                for (code, name) in options {
                    let library = library.clone();
                    menu = menu.item(
                        PopupMenuItem::new(name)
                            .checked(
                                current == code
                                    || (code == "system"
                                        && !crate::i18n::LANGUAGES
                                            .iter()
                                            .any(|l| l.code == current)),
                            )
                            .on_click(move |_, _, cx| {
                                library.update(cx, |l, cx| {
                                    l.store.settings.general.language = code.to_string();
                                    l.save_settings(cx);
                                });
                                crate::i18n::set(code);
                                cx.set_menus(crate::actions::menus());
                                cx.refresh_windows();
                            }),
                    );
                }
                menu
            })
            .into_any_element()
    }

    fn font_size_control(&self, size: u8, cx: &mut Context<Self>) -> AnyElement {
        let button = |id: &'static str, target: u8| {
            Button::new(id)
                .small()
                .disabled(size == target)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.update(cx, true, |s| s.general.font_size = target);
                    crate::theme::reapply(window, cx);
                }))
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(button("font-smaller", (size - 1).max(MIN_FONT_SIZE)).label("−"))
            .child(div().w(px(36.)).text_center().child(size.to_string()))
            .child(button("font-larger", (size + 1).min(MAX_FONT_SIZE)).label("+"))
            .child(
                button("font-default", DEFAULT_FONT_SIZE)
                    .ghost()
                    .icon(icon("rotate-ccw"))
                    .tooltip(t!("Reset to Default")),
            )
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
            .unwrap_or_else(|| t!("Not set").into());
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
            .child(self.heading(t!("General"), t!("Reading, appearance and where PDFs live."), cx))
            .child(
                self.group(t!("Reading"), cx)
                    .child(self.row(
                        t!("PDF reader"),
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().text_size(scaled(12.)).text_color(p.text_secondary).child(reader))
                            .child(Button::new("choose-reader").small().label(t!("Choose…")).on_click(cx.listener(
                                |_this, _, _, cx| {
                                    let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
                                        files: true,
                                        directories: false,
                                        multiple: false,
                                        prompt: Some(t!("Choose Reader").into()),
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
                                d.child(Button::new("default-reader").small().ghost().label(t!("Use Default")).on_click(
                                    cx.listener(|this, _, _, cx| this.update(cx, true, |s| s.general.pdf_reader = None)),
                                ))
                            }),
                        cx,
                    ))
                    .child(self.row(t!("Language"), self.language_menu(&g.language), cx))
                    .child(self.row(
                        t!("Appearance"),
                        self.segmented(
                            "appearance",
                            &[(Appearance::System, t!("System")), (Appearance::Light, t!("Light")), (Appearance::Dark, t!("Dark"))],
                            g.appearance,
                            cx,
                            |s, v| s.general.appearance = v,
                        ),
                        cx,
                    ))
                    .child(self.row(t!("Font size"), self.font_size_control(g.font_size, cx), cx)),
            )
            .child(
                self.group(t!("Organize PDFs"), cx)
                    .child(
                        div()
                            .text_size(scaled(12.))
                            .text_color(p.text_secondary)
                            .child(t!("Copy or move linked PDFs into one folder — an iCloud Drive or Dropbox folder syncs them — sorted into subfolders.")),
                    )
                    .child(self.row(
                        t!("Folder"),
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
                                    .text_size(scaled(12.))
                                    .text_color(p.text_secondary)
                                    .child(folder),
                            )
                            .child(Button::new("choose-folder").small().label(t!("Choose…")).on_click(cx.listener(
                                |_this, _, _, cx| {
                                    let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
                                        files: false,
                                        directories: true,
                                        multiple: false,
                                        prompt: Some(t!("Use Folder").into()),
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
                        t!("Method"),
                        self.segmented(
                            "organize-mode",
                            &[(OrganizeMode::Copy, t!("Copy")), (OrganizeMode::Move, t!("Move"))],
                            g.organize_mode,
                            cx,
                            |s, v| s.general.organize_mode = v,
                        ),
                        cx,
                    ))
                    .child(self.row(
                        t!("Subfolders"),
                        {
                            let library = self.library.clone();
                            Button::new("organize-scheme")
                                .small()
                                .label(crate::i18n::t(g.organize_scheme.label()))
                                .dropdown_menu(move |mut menu, _, _| {
                                    for scheme in OrganizeScheme::ALL {
                                        let library = library.clone();
                                        menu = menu.item(PopupMenuItem::new(crate::i18n::t(scheme.label())).on_click(move |_, _, cx| {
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
                        t!("Organize automatically on import"),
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
                self.group(t!("Rename PDFs"), cx)
                    .child(self.row(
                        t!("Rename automatically on import"),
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
                    .child(self.row(t!("Name template"), div().w(px(300.)).child(Input::new(&self.rename_tpl).small()), cx))
                    .child(
                        div()
                            .text_size(scaled(11.))
                            .text_color(p.text_tertiary)
                            .child("{auth} {year} {title} {fulltitle} {citekey} {journal}"),
                    )
                    .when_some(preview, |d, preview| {
                        d.child(
                            div()
                                .text_size(scaled(11.))
                                .text_color(p.text_secondary)
                                .child(tf!("Example: {example}", example = preview)),
                        )
                    }),
            )
            .child(
                self.group(t!("Deleting"), cx).child(self.row(
                    t!("Also trash the PDF when deleting a paper (default)"),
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
                .tooltip(t!("Reset to Default"))
                .on_click(move |_, window, cx| {
                    state.update(cx, |s, cx| s.set_value(default, window, cx));
                })
        };
        let _ = window;
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.heading(t!("Template"), t!("Customize the export template used across Trellis."), cx))
            .child(
                self.group(t!("Template Body"), cx)
                    .child(
                        div()
                            .relative()
                            .font_family(MONO)
                            .text_size(scaled(12.))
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
                self.group(t!("Annotation Template"), cx)
                    .child(
                        div()
                            .text_size(scaled(12.))
                            .text_color(p.text_secondary)
                            .child(t!("How each PDF annotation is rendered in detailed exports.")),
                    )
                    .child(
                        div()
                            .relative()
                            .font_family(MONO)
                            .text_size(scaled(12.))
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
                d.child(div().text_size(scaled(12.)).text_color(gpui::red()).child(e))
            })
            .child(
                self.group(t!("Variables"), cx)
                    .child(
                        div()
                            .text_size(scaled(12.))
                            .text_color(p.text_secondary)
                            .child("{{variable}} substitutes; {{#variable}}…{{/variable}} renders only when it has a value; {{^variable}}…{{/variable}} only when it is empty."),
                    )
                    .child(div().text_size(scaled(11.)).font_weight(FontWeight::SEMIBOLD).child(t!("Metadata template")))
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(scaled(11.))
                            .text_color(p.text_secondary)
                            .child(template::METADATA_VARIABLES.join(", ")),
                    )
                    .child(div().text_size(scaled(11.)).font_weight(FontWeight::SEMIBOLD).child(t!("Annotation template")))
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(scaled(11.))
                            .text_color(p.text_secondary)
                            .child(template::ANNOTATION_VARIABLES.join(", ")),
                    ),
            )
            .when_some(preview, |d, preview| {
                d.child(
                    self.group(t!("Preview"), cx).child(
                        div()
                            .font_family(MONO)
                            .text_size(scaled(11.))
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
                .label(t!("Presets"))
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
            .child(self.heading(t!("Citation & Export"), t!("Citekeys, BibTeX fields and note export."), cx))
            .child(
                self.group(t!("Citekeys"), cx)
                    .child(self.row(
                        t!("Pattern"),
                        div()
                            .flex()
                            .gap_2()
                            .child(div().w(px(220.)).font_family(MONO).child(Input::new(&self.citekey).small()))
                            .child(pattern_menu),
                        cx,
                    ))
                    .child(
                        div()
                            .text_size(scaled(11.))
                            .text_color(p.text_tertiary)
                            .child("{auth} {Auth} {AUTH} {year} {shortyear} {title} {Title}"),
                    )
                    .when_some(example, |d, ex| {
                        d.child(div().text_size(scaled(11.)).text_color(p.text_secondary).child(tf!("Example: {example}", example = ex)))
                    })
                    .child(self.row(
                        t!("Assign citekeys to new papers"),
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
                self.group(t!("BibTeX Fields"), cx).child(
                    div()
                        .grid()
                        .grid_cols(2)
                        .gap_2()
                        .child(check("f-doi", "DOI", fields.doi, |f, v| f.doi = v))
                        .child(check("f-url", "URL", fields.url, |f, v| f.url = v))
                        .child(check("f-isbn", "ISBN", fields.isbn, |f, v| f.isbn = v))
                        .child(check("f-eprint", t!("arXiv eprint"), fields.eprint, |f, v| f.eprint = v))
                        .child(check("f-abstract", t!("Abstract"), fields.abstract_text, |f, v| f.abstract_text = v))
                        .child(check("f-note", t!("Notes"), fields.note, |f, v| f.note = v))
                        .child(check("f-keywords", t!("Tags as keywords"), fields.keywords, |f, v| f.keywords = v))
                        .child(check("f-file", t!("PDF path (file)"), fields.file, |f, v| f.file = v)),
                ),
            )
            .child(
                self.group(t!("Note Export"), cx)
                    .child(self.row(
                        t!("Format"),
                        self.segmented(
                            "export-format",
                            &[
                                (ExportFormat::Auto, t!("Automatic")),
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
                            .text_size(scaled(11.))
                            .text_color(p.text_tertiary)
                            .child(t!("Automatic writes .textbundle when a note carries annotation images, .md otherwise.")),
                    )
                    .child(self.row(
                        t!("Include annotations"),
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
                self.group(t!("Automation"), cx)
                    .child(
                        div()
                            .text_size(scaled(12.))
                            .text_color(p.text_secondary)
                            .child(t!("Shortcuts and scripts can render papers with your template through the command-line tool, and open papers with trellis:// links.")),
                    )
                    .child(div().font_family(MONO).text_size(scaled(11.)).child(format!("{cli} pick --annotations")))
                    .child(div().font_family(MONO).text_size(scaled(11.)).child(format!("{cli} render --citekey vaswani:2017")))
                    .child(div().font_family(MONO).text_size(scaled(11.)).child("open trellis://paper/<id>")),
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
                    .text_size(scaled(11.))
                    .whitespace_normal()
                    .child(text),
            )
            .child(
                Button::new(id)
                    .xsmall()
                    .ghost()
                    .icon(icon("copy"))
                    .tooltip(t!("Copy"))
                    .on_click(move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                        notify(window, cx, t!("Copied"));
                    }),
            )
            .into_any_element()
    }

    fn note(&self, text: &'static str, cx: &App) -> AnyElement {
        div()
            .text_size(scaled(12.))
            .text_color(palette(cx).text_secondary)
            .child(text)
            .into_any_element()
    }

    fn label(&self, text: &'static str) -> AnyElement {
        div()
            .pt_1()
            .text_size(scaled(12.))
            .font_weight(FontWeight::MEDIUM)
            .child(text)
            .into_any_element()
    }

    fn ai(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let cli = cli_path();
        let allow = self.settings(cx).ai.allow_changes;
        let prompt = ai::skill_prompt(&cli);
        let prompt_preview = format!("{}\n…", prompt.split("\n\n").next().unwrap_or_default());
        let cli_missing = !cli.exists();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.heading(
                t!("AI"),
                t!("Let Claude, ChatGPT, Cursor and other AI assistants search, read and cite your library."),
                cx,
            ))
            .when(cli_missing, |d| {
                d.child(
                    div()
                        .text_size(scaled(12.))
                        .text_color(gpui::red())
                        .child(tf!(
                            "The trellis command-line tool is missing from {folder}. Reinstall Trellis, or build it with cargo build -p trellis-cli.",
                            folder = cli.parent().map(|d| d.display().to_string()).unwrap_or_default()
                        )),
                )
            })
            .child(
                self.group(t!("Access"), cx)
                    .child(self.row(
                        t!("Let assistants change the library"),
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
                        t!("Assistants can always search, read and cite. With this on they can also write paper notes, tag and file papers, and add papers by DOI, arXiv id or ISBN. They can never delete anything."),
                        cx,
                    )),
            )
            .child(
                self.group(t!("Connect with MCP"), cx)
                    .child(self.note(
                        t!("Trellis serves your library to assistants over the Model Context Protocol. Add it once to each assistant you use; Trellis doesn't need to be running."),
                        cx,
                    ))
                    .child(self.label(t!("Claude Code — run in a terminal")))
                    .child(self.copyable("copy-claude-code", ai::claude_code_command(&cli), cx))
                    .child(self.label(t!("Codex — run in a terminal")))
                    .child(self.copyable("copy-codex", ai::codex_command(&cli), cx))
                    .child(self.label(t!("Claude Desktop, Cursor and other apps")))
                    .child(self.note(
                        t!("Add this to the app's MCP configuration. In Claude Desktop: Settings → Developer → Edit Config, then restart Claude."),
                        cx,
                    ))
                    .child(self.copyable("copy-config", ai::mcp_config(&cli), cx)),
            )
            .child(
                self.group(t!("Skill"), cx)
                    .child(self.note(
                        t!("The Trellis skill teaches your agent how to work with your library: search before answering, cite with your citekeys and never invent references, give page numbers, and write literature reviews and reading notes."),
                        cx,
                    ))
                    .child(self.note(
                        t!("Copy this prompt and send it to Claude Code, Codex or another agent. The skill is inside it; the agent saves it where it keeps skills."),
                        cx,
                    ))
                    .child(
                        div()
                            .p_2()
                            .rounded(px(7.))
                            .bg(p.chip)
                            .font_family(MONO)
                            .text_size(scaled(11.))
                            .text_color(p.text_secondary)
                            .child(prompt_preview),
                    )
                    .child(
                        div().flex().child(
                            Button::new("copy-skill-prompt")
                                .small()
                                .primary()
                                .icon(icon("copy"))
                                .label(t!("Copy Prompt"))
                                .on_click(move |_, window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(prompt.clone()));
                                    notify(window, cx, t!("Copied the prompt. Paste it into your agent."));
                                }),
                        ),
                    ),
            )
            .into_any_element()
    }

    fn sync(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let settings = self.settings(cx);
        let enabled = settings.sync.enabled;
        let custom = settings.sync.folder.is_some();
        let folder = crate::sync::folder(&settings);
        let state = SyncState::global(cx);
        let (status, failed, running, devices) = {
            let st = state.read(cx);
            let (status, failed) = if !enabled {
                (String::new(), false)
            } else if st.running {
                (t!("Syncing…").to_string(), false)
            } else if let Some(e) = &st.error {
                (e.clone(), true)
            } else if let Some(at) = st.last {
                (tf!("Last synced {time}", time = at.format("%H:%M")), false)
            } else {
                (t!("Not synced yet").to_string(), false)
            };
            (status, failed, st.running, st.devices.clone())
        };
        let start = {
            let state = state.clone();
            move |cx: &mut App| state.update(cx, |s, cx| s.start(cx))
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.heading(
                t!("Sync"),
                t!("Keep your library the same on every Mac you use, through iCloud Drive."),
                cx,
            ))
            .child(
                self.group(t!("iCloud Drive"), cx)
                    .child(self.row(
                        t!("Sync this library"),
                        Switch::new("sync-enabled").checked(enabled).on_click({
                            let library = self.library.clone();
                            let start = start.clone();
                            move |v, _, cx| {
                                let v = *v;
                                library.update(cx, |l, cx| {
                                    l.store.settings.sync.enabled = v;
                                    l.save_settings(cx);
                                });
                                if v {
                                    start(cx);
                                }
                            }
                        }),
                        cx,
                    ))
                    .child(self.note(
                        t!("Papers, notes, tags, collections, highlights and reading positions sync. PDFs are copied into the sync folder so every Mac can open them. Settings stay on each Mac."),
                        cx,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .min_w_0()
                                    .font_family(MONO)
                                    .text_size(scaled(11.))
                                    .text_color(p.text_secondary)
                                    .child(folder.as_ref().map_or("—".to_string(), |f| f.display().to_string())),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_none()
                                    .gap_2()
                                    .when(custom, |d| {
                                        d.child(Button::new("sync-icloud").small().ghost().label(t!("Use iCloud Drive")).on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.update(cx, true, |s| s.sync.folder = None);
                                            }),
                                        ))
                                    })
                                    .when_some(folder.clone().filter(|f| f.exists()), |d, f| {
                                        d.child(Button::new("sync-reveal").small().ghost().label(t!("Show in Finder")).on_click(
                                            move |_, _, cx| cx.reveal_path(&f),
                                        ))
                                    })
                                    .child(Button::new("sync-folder").small().label(t!("Choose…")).on_click(cx.listener(
                                        |_this, _, _, cx| {
                                            let rx = cx.prompt_for_paths(gpui::PathPromptOptions {
                                                files: false,
                                                directories: true,
                                                multiple: false,
                                                prompt: Some(t!("Use Folder").into()),
                                            });
                                            cx.spawn(async move |this, cx| {
                                                if let Ok(Ok(Some(paths))) = rx.await
                                                    && let Some(dir) = paths.into_iter().next()
                                                {
                                                    this.update(cx, |this, cx| {
                                                        this.update(cx, true, |s| s.sync.folder = Some(dir));
                                                    })
                                                    .ok();
                                                }
                                            })
                                            .detach();
                                        },
                                    ))),
                            ),
                    )
                    .when(enabled, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    div()
                                        .text_size(scaled(12.))
                                        .text_color(if failed { gpui::red() } else { p.text_secondary })
                                        .child(status),
                                )
                                .child(
                                    Button::new("sync-now")
                                        .small()
                                        .label(t!("Sync Now"))
                                        .loading(running)
                                        .on_click(move |_, _, cx| start(cx)),
                                ),
                        )
                    }),
            )
            .when(enabled && !devices.is_empty(), |d| {
                d.child(self.group(t!("Devices"), cx).children(devices.into_iter().map(|dev| {
                    let when = chrono::DateTime::from_timestamp_millis(dev.last_sync)
                        .map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
                        .unwrap_or_default();
                    let name = if dev.this {
                        tf!("{name} (this Mac)", name = dev.name)
                    } else {
                        dev.name
                    };
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(scaled(13.))
                        .child(icon("laptop").size(px(15.)).text_color(p.text_secondary))
                        .child(div().flex_1().child(name))
                        .child(div().text_size(scaled(12.)).text_color(p.text_secondary).child(when))
                })))
            })
            .into_any_element()
    }

    fn backup(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let dir = self.library.read(cx).store.dir.clone();
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.heading(t!("Backup"), t!("Keep your library safe, or bring one in from Zotero."), cx))
            .child(
                self.group(t!("Backup & Restore"), cx)
                    .child(
                        div()
                            .text_size(scaled(12.))
                            .text_color(p.text_secondary)
                            .child(t!("A backup holds the library database and settings. Linked PDFs are not included.")),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(Button::new("backup").small().label(t!("Back Up Library…")).on_click(cx.listener(
                                |this, _, window, cx| this.create_backup(window, cx),
                            )))
                            .child(Button::new("restore").small().label(t!("Restore from Backup…")).on_click(cx.listener(
                                |this, _, window, cx| this.restore_backup(window, cx),
                            ))),
                    ),
            )
            .child(
                self.group(t!("Import from External Sources"), cx)
                    .child(
                        div()
                            .text_size(scaled(12.))
                            .text_color(p.text_secondary)
                            .child(t!("Zotero: select the folder containing your zotero.sqlite file. Items, collections (up to three levels), tags and PDF attachments are imported.")),
                    )
                    .child(Button::new("zotero").small().label(t!("Import from Zotero…")).on_click(cx.listener(
                        |this, _, window, cx| this.import_zotero(window, cx),
                    ))),
            )
            .child(
                self.group(t!("Library Location"), cx).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().font_family(MONO).text_size(scaled(11.)).text_color(p.text_secondary).child(dir.display().to_string()))
                        .child(Button::new("reveal-lib").small().ghost().label(t!("Show in Finder")).on_click(move |_, _, cx| {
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
                    Ok(m) => notify(window, cx, tf!("Backed up {n} papers", n = m.papers)),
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
            prompt: Some(t!("Restore").into()),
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
                    t!("Restore this backup?"),
                    t!("The backup will replace your library. This cannot be undone. Sync will pause. When you resume sync, records deleted before the restore can return on other devices."),
                    t!("Restore"),
                    None,
                    move |_, window, cx| {
                        if SyncState::global(cx).read(cx).running {
                            notify_error(window, cx, t!("Wait for sync to finish before restoring a backup."));
                            return;
                        }
                        let result = library.update(cx, |l, cx| {
                            let r = trellis_core::backup::restore(&mut l.store, &path);
                            cx.notify();
                            r
                        });
                        match result {
                            Ok(m) => {
                                crate::theme::reapply(window, cx);
                                notify(window, cx, tf!("Restored {n} papers", n = m.papers));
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
            prompt: Some(t!("Import").into()),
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
                        tf!(
                            "Imported {added} papers ({pdfs} with PDFs) and {collections} collections; skipped {skipped} duplicates",
                            added = s.added,
                            pdfs = s.with_pdf,
                            collections = s.collections,
                            skipped = s.skipped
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
            Section::Sync => self.sync(cx),
            Section::Backup => self.backup(cx),
        };
        div()
            .size_full()
            .flex()
            .bg(p.window)
            .text_color(p.text)
            .text_size(scaled(13.))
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
                            .text_size(scaled(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.text_secondary)
                            .child(t!("Trellis Settings")),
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
