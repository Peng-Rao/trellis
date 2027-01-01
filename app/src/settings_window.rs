//! The Settings window: General, Template, Citation & Export, AI, Sync, Backup.
//! It is a second window over the same state as the main one.

use std::path::PathBuf;

use rune::{
    Color, El, FileDialogOptions, Icon, PopupItem, PopupMenu, ScrollSpec, TextEdit, TextStyle, Tx,
    col, el, icon, row, spacer, text, text_input,
};
use rune_kit::Switch;
use trellis_core::ai;
use trellis_core::opencode::{self, Error};
use trellis_core::settings::{
    Appearance, DEFAULT_FONT_SIZE, ExportFormat, MAX_FONT_SIZE, MIN_FONT_SIZE, OrganizeScheme,
    Settings,
};
use trellis_core::template;

use crate::assistant::Status;
use crate::icons;
use crate::state::Trellis;
use crate::theme::Look;
use crate::util::button;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    #[default]
    General,
    Template,
    Citation,
    Ai,
    Sync,
    Backup,
}

pub struct SettingsState {
    pub section: Section,
    meta_tpl: TextEdit,
    ann_tpl: TextEdit,
    rename_tpl: TextEdit,
    citekey: TextEdit,
    template_error: Option<String>,
    /// A backup chosen to restore, waiting for the user to confirm.
    restore: Option<PathBuf>,
}

impl SettingsState {
    pub fn new(s: &Settings) -> Self {
        Self {
            section: Section::General,
            meta_tpl: TextEdit::new(s.templates.metadata.clone()),
            ann_tpl: TextEdit::new(s.templates.annotation.clone()),
            rename_tpl: TextEdit::new(s.general.rename_template.clone()),
            citekey: TextEdit::new(s.citation.citekey_pattern.clone()),
            template_error: None,
            restore: None,
        }
    }
}

/// The `trellis` CLI beside the running app, which the skill has agents run.
fn cli_path() -> PathBuf {
    std::env::current_exe()
        .map(|exe| ai::cli_beside(&exe))
        .unwrap_or_else(|_| "trellis".into())
}

impl Trellis {
    /// Changes a setting and saves the file.
    fn set(&mut self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.store.settings);
        self.save_settings();
    }

    fn edit_template(&mut self, metadata: bool, save: bool) {
        let text = if metadata {
            self.settings.meta_tpl.text.clone()
        } else {
            self.settings.ann_tpl.text.clone()
        };
        match template::Template::parse(&text) {
            Ok(_) => {
                self.settings.template_error = None;
                let s = &mut self.store.settings.templates;
                if metadata {
                    s.metadata = text;
                } else {
                    s.annotation = text;
                }
                if save {
                    self.save_settings();
                }
            }
            Err(e) => self.settings.template_error = Some(e.0),
        }
    }

    fn set_language(&mut self, code: &str) {
        self.set(|s| s.general.language = code.to_string());
        crate::i18n::set(code);
        if let Some(handle) = &self.handle
            && let Err(e) = handle.set_menu(crate::actions::menu_items())
        {
            tracing::warn!("could not rebuild the menus: {e:?}");
        }
    }

    fn create_backup(&mut self, tx: &mut Tx) {
        let name = format!(
            "Trellis Backup {}.zip",
            chrono::Local::now().format("%Y-%m-%d")
        );
        let options = FileDialogOptions {
            file_name: Some(name),
            directory: std::env::var_os("HOME").map(PathBuf::from),
            ..Default::default()
        };
        tx.save_file(options, |s: &mut Trellis, result, _: &mut Tx| {
            let Ok(Some(path)) = result else { return };
            match trellis_core::backup::create(&s.store, &path) {
                Ok(m) => s.notify(tf!("Backed up {n} papers", n = m.papers)),
                Err(e) => s.error(e.to_string()),
            }
        });
    }

    fn choose_backup(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: t!("Restore").into(),
            ..Default::default()
        }
        .filter("Trellis Backup", &["zip"]);
        tx.open_files(options, |s: &mut Trellis, result, _: &mut Tx| {
            if let Ok(Some(paths)) = result {
                s.settings.restore = paths.into_iter().next();
            }
        });
    }

    fn restore_backup(&mut self) {
        let Some(path) = self.settings.restore.take() else {
            return;
        };
        if self.sync.running {
            self.error(t!("Wait for sync to finish before restoring a backup."));
            return;
        }
        if self.copying_pdfs() {
            self.error(t!(
                "Wait until the PDFs are copied before restoring a backup."
            ));
            return;
        }
        let result = trellis_core::backup::restore(&mut self.store, &path);
        self.mutate(|_| Ok(()));
        self.copy_all_pdfs();
        self.settings = SettingsState::new(&self.store.settings);
        self.settings.section = Section::Backup;
        self.reload_assistant();
        match result {
            Ok(m) => self.notify(tf!("Restored {n} papers", n = m.papers)),
            Err(e) => self.error(e.to_string()),
        }
    }

    fn import_zotero(&mut self, tx: &mut Tx) {
        let options = FileDialogOptions {
            title: t!("Import").into(),
            ..Default::default()
        }
        .allow_directories(true);
        tx.open_files(options, |s: &mut Trellis, result, _: &mut Tx| {
            let Ok(Some(paths)) = result else { return };
            let Some(dir) = paths.into_iter().next() else {
                return;
            };
            let result = trellis_core::zotero::import(&mut s.store, &dir);
            s.mutate(|_| Ok(()));
            match result {
                Ok(z) => s.notify(tf!(
                    "Imported {added} papers ({pdfs} with PDFs) and {collections} collections; skipped {skipped} duplicates",
                    added = z.added,
                    pdfs = z.with_pdf,
                    collections = z.collections,
                    skipped = z.skipped
                )),
                Err(e) => s.error(e.to_string()),
            }
        });
    }

    /// Picks a file or folder, then stores it with `set`.
    fn choose_path(
        &mut self,
        tx: &mut Tx,
        title: &str,
        folder: bool,
        set: fn(&mut Settings, PathBuf),
    ) {
        let options = FileDialogOptions {
            title: title.into(),
            ..Default::default()
        }
        .allow_directories(folder);
        tx.open_files(options, move |s: &mut Trellis, result, _: &mut Tx| {
            if let Ok(Some(paths)) = result
                && let Some(path) = paths.into_iter().next()
            {
                s.set(|st| set(st, path));
            }
        });
    }
}

// Building blocks

fn heading(look: &Look, title: &str, subtitle: &str) -> El {
    col()
        .w_full()
        .gap(4.0)
        .pb(8.0)
        .child(
            text(title.to_string())
                .font(look.ty(17.0, 600.0))
                .color(look.p.text),
        )
        .child(
            text(subtitle.to_string())
                .font(look.ty(12.0, 400.0))
                .color(look.p.text_secondary)
                .wrap(),
        )
}

fn group(look: &Look, title: &str) -> El {
    col()
        .w_full()
        .gap(12.0)
        .padding(16.0)
        .radius(10.0)
        .border(1.0, look.p.separator)
        .child(
            text(title.to_string())
                .font(look.ty(13.0, 600.0))
                .color(look.p.text),
        )
}

fn setting_row(look: &Look, label: &str, control: El) -> El {
    row()
        .w_full()
        .gap(16.0)
        .items_center()
        .child(
            text(label.to_string())
                .font(look.body())
                .color(look.p.text)
                .wrap()
                .shrink()
                .grow(1.0),
        )
        .child(control)
}

fn note(look: &Look, s: &str) -> El {
    text(s.to_string())
        .font(look.ty(12.0, 400.0))
        .color(look.p.text_secondary)
        .wrap()
        .w_full()
}

fn hint(look: &Look, s: &str) -> El {
    text(s.to_string())
        .font(look.ty(11.0, 400.0))
        .color(look.p.text_tertiary)
        .wrap()
        .w_full()
}

fn mono(look: &Look) -> TextStyle {
    look.ty(11.0, 400.0).mono()
}

fn switch(look: &Look, key: &str, on: bool, toggle: fn(&mut Trellis)) -> El {
    Switch::new(on)
        .key(key.to_string())
        .on_toggle(move |s: &mut Trellis| toggle(s))
        .build(&look.kit)
}

/// Choices side by side, the current one raised.
fn segmented<T: Copy + PartialEq + 'static>(
    look: &Look,
    key: &str,
    options: &[(T, &str)],
    current: T,
    on: fn(&mut Settings, T),
) -> El {
    let p = look.p;
    let mut seg = row()
        .key(key.to_string())
        .role("radiogroup")
        .padding(2.0)
        .radius(7.0)
        .fill(p.chip);
    for (i, (value, label)) in options.iter().enumerate() {
        let value = *value;
        let active = value == current;
        let mut item = row()
            .key(format!("{key}-{i}"))
            .role("radio")
            .label(label.to_string())
            .checked(active)
            .focusable(true)
            .px(12.0)
            .py(3.0)
            .radius(5.0)
            .on_press(move |s: &mut Trellis| s.set(|st| on(st, value)))
            .child(
                text(label.to_string())
                    .font(look.ty(12.0, 400.0))
                    .color(p.text)
                    .a11y_hidden(),
            );
        if active {
            item = item
                .fill(p.content)
                .shadow(1.0, 2.0, Color::BLACK.alpha(0.12));
        }
        seg = seg.child(item);
    }
    seg
}

fn field(look: &Look, key: &str, edit: &TextEdit, width: f32, mono_font: bool) -> El {
    let p = look.p;
    text_input(
        edit,
        if mono_font {
            look.ty(12.0, 400.0).mono()
        } else {
            look.body()
        },
    )
    .key(key.to_string())
    .single_line()
    .align_y(rune::Align::Center)
    .color(p.text)
    .w(width)
    .h(look.px(26.0))
    .px(8.0)
    .radius(6.0)
    .fill(p.window)
    .border(1.0, p.separator)
    .focus_border(p.accent)
}

fn copyable(look: &Look, key: &str, value: String) -> El {
    let p = look.p;
    let copied = value.clone();
    row()
        .key(key.to_string())
        .w_full()
        .gap(8.0)
        .padding(8.0)
        .radius(7.0)
        .fill(p.chip)
        .child(
            text(value)
                .font(mono(look))
                .color(p.text)
                .wrap()
                .selectable(true)
                .shrink()
                .grow(1.0),
        )
        .child(crate::util::icon_button(
            look,
            &format!("{key}-copy"),
            &icons::COPY,
            t!("Copy"),
            move |s, tx| {
                tx.copy(copied.clone());
                s.notify(t!("Copied"));
            },
        ))
}

// Sections

fn general(s: &Trellis, look: &Look) -> El {
    let p = look.p;
    let g = &s.store.settings.general;
    let reader = g
        .pdf_reader
        .as_ref()
        .and_then(|r| r.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "Trellis".into());
    let preview = s
        .store
        .lib
        .papers
        .first()
        .map(|paper| trellis_core::files::rename_filename(&g.rename_template, paper));
    let language = crate::i18n::LANGUAGES
        .iter()
        .find(|l| l.code == g.language)
        .map_or(t!("System"), |l| l.name);
    let mut reading_control = row()
        .gap(8.0)
        .items_center()
        .child(
            text(reader)
                .font(look.ty(12.0, 400.0))
                .color(p.text_secondary),
        )
        .child(button(
            look,
            "choose-reader",
            t!("Choose…"),
            false,
            |s, tx| {
                s.choose_path(tx, t!("Choose Reader"), false, |st, app| {
                    st.general.pdf_reader = Some(app)
                })
            },
        ));
    if g.pdf_reader.is_some() {
        reading_control = reading_control.child(button(
            look,
            "default-reader",
            t!("Use Default"),
            false,
            |s, _| s.set(|st| st.general.pdf_reader = None),
        ));
    }
    let size = g.font_size;
    let size_button = |key: &str, label: &str, target: u8| {
        let b = button(look, key, label, false, move |s, _| {
            s.set(|st| st.general.font_size = target)
        });
        if size == target { b.opacity(0.4) } else { b }
    };
    let folder = trellis_core::files::pdf_dir(&s.store.dir);
    let shown = folder.display().to_string();
    let mut pdfs = group(look, t!("PDFs"))
        .child(note(
            look,
            t!(
                "Trellis keeps a copy of every PDF in its own folder, so your papers don’t depend on files elsewhere. The files you import stay where they are, unchanged."
            ),
        ))
        .child(setting_row(
            look,
            t!("Folder"),
            row()
                .gap(8.0)
                .items_center()
                .child(
                    text(shown)
                        .font(look.ty(12.0, 400.0))
                        .color(p.text_secondary)
                        .max_w(300.0)
                        .truncate_middle(),
                )
                .child(button(
                    look,
                    "reveal-pdfs",
                    t!("Show in Finder"),
                    false,
                    move |_, tx| {
                        // Made with the first PDF.
                        let _ = std::fs::create_dir_all(&folder);
                        let _ = tx.reveal_path(&folder);
                    },
                )),
        ))
        .child(setting_row(
            look,
            t!("Subfolders"),
            button(
                look,
                "organize-scheme",
                crate::i18n::t(g.organize_scheme.label()),
                false,
                |s, tx| scheme_menu(s, tx),
            ),
        ))
        .child(hint(
            look,
            t!(
                "New PDFs go into these subfolders. To move one that is there already, choose Organize PDF in its paper’s menu."
            ),
        ));
    if let Some(run) = s.copy_progress() {
        pdfs = pdfs.child(note(
            look,
            &format!("{} {}/{}", run.label, run.done, run.total),
        ));
    } else if !s.copies.failed.is_empty() {
        pdfs = pdfs
            .child(
                text(t!("These PDFs could not be copied:"))
                    .font(look.body())
                    .color(p.text),
            )
            .child(crate::pdf_copies::not_copied_list(
                look,
                &s.copies.failed,
                200.0,
            ))
            .child(row().child(button(
                look,
                "retry-pdfs",
                t!("Try Again"),
                false,
                |s, _| s.retry_pdfs(),
            )));
    }
    let mut rename = group(look, t!("Rename PDFs"))
        .child(setting_row(
            look,
            t!("Rename automatically on import"),
            switch(look, "rename-on-import", g.rename_on_import, |s| {
                s.set(|st| st.general.rename_on_import = !st.general.rename_on_import)
            }),
        ))
        .child(setting_row(
            look,
            t!("Name template"),
            field(
                look,
                "rename-template",
                &s.settings.rename_tpl,
                300.0,
                false,
            )
            .on_edit(|s: &mut Trellis| &mut s.settings.rename_tpl)
            .on_input_change(|s: &mut Trellis, _: &mut Tx| {
                let t = s.settings.rename_tpl.text.clone();
                s.store.settings.general.rename_template = t;
            })
            .on_focus_lost(|s: &mut Trellis, _: &mut Tx| s.save_settings()),
        ))
        .child(hint(
            look,
            "{auth} {year} {title} {fulltitle} {citekey} {journal}",
        ));
    if let Some(preview) = preview {
        rename = rename.child(note(look, &tf!("Example: {example}", example = preview)));
    }
    col()
        .w_full()
        .gap(16.0)
        .child(heading(
            look,
            t!("General"),
            t!("Reading, appearance and where PDFs live."),
        ))
        .child(
            group(look, t!("Reading"))
                .child(setting_row(look, t!("PDF reader"), reading_control))
                .child(setting_row(
                    look,
                    t!("Language"),
                    button(look, "language", language, false, |_, tx| language_menu(tx)),
                ))
                .child(setting_row(
                    look,
                    t!("Appearance"),
                    segmented(
                        look,
                        "appearance",
                        &[
                            (Appearance::System, t!("System")),
                            (Appearance::Light, t!("Light")),
                            (Appearance::Dark, t!("Dark")),
                        ],
                        g.appearance,
                        |s, v| s.general.appearance = v,
                    ),
                ))
                .child(setting_row(
                    look,
                    t!("Font size"),
                    row()
                        .gap(4.0)
                        .items_center()
                        .child(size_button(
                            "font-smaller",
                            "−",
                            size.saturating_sub(1).max(MIN_FONT_SIZE),
                        ))
                        .child(
                            text(size.to_string())
                                .font(look.body())
                                .color(p.text)
                                .w(36.0)
                                .align(rune::Align::Center),
                        )
                        .child(size_button(
                            "font-larger",
                            "+",
                            (size + 1).min(MAX_FONT_SIZE),
                        ))
                        .child(crate::util::icon_button(
                            look,
                            "font-default",
                            &icons::ROTATE_CCW,
                            t!("Reset to Default"),
                            |s, _| s.set(|st| st.general.font_size = DEFAULT_FONT_SIZE),
                        )),
                )),
        )
        .child(pdfs)
        .child(rename)
        .child(group(look, t!("Deleting")).child(setting_row(
            look,
            t!("Also trash the PDF when deleting a paper (default)"),
            switch(look, "delete-pdf", g.delete_pdf_with_paper, |s| {
                s.set(|st| st.general.delete_pdf_with_paper = !st.general.delete_pdf_with_paper)
            }),
        )))
}

fn language_menu(tx: &mut Tx) {
    let mut menu = PopupMenu::new().item(PopupItem::new("system", t!("System")));
    for l in crate::i18n::LANGUAGES {
        menu = menu.item(PopupItem::new(l.code, l.name));
    }
    tx.popup_menu(menu, "language", |s: &mut Trellis, picked, _| {
        if let Some(code) = picked {
            s.set_language(code);
        }
    });
}

fn scheme_menu(s: &Trellis, tx: &mut Tx) {
    let current = s.store.settings.general.organize_scheme;
    let mut menu = PopupMenu::new();
    for (i, scheme) in OrganizeScheme::ALL.into_iter().enumerate() {
        menu = menu.item(
            PopupItem::new(i.to_string(), crate::i18n::t(scheme.label()))
                .checked(scheme == current),
        );
    }
    tx.popup_menu(menu, "organize-scheme", |s: &mut Trellis, picked, _| {
        if let Some(scheme) = picked
            .and_then(|i| i.parse::<usize>().ok())
            .and_then(|i| OrganizeScheme::ALL.get(i).copied())
        {
            s.set(|st| st.general.organize_scheme = scheme);
        }
    });
}

fn template_field(s: &mut Trellis, metadata: bool) -> &mut TextEdit {
    if metadata {
        &mut s.settings.meta_tpl
    } else {
        &mut s.settings.ann_tpl
    }
}

fn template_editor(
    look: &Look,
    key: &'static str,
    edit: &TextEdit,
    lines: f32,
    metadata: bool,
    default: &'static str,
) -> El {
    let p = look.p;
    el().w_full()
        .child(
            text_input(edit, look.ty(12.0, 400.0).mono())
                .key(key)
                .return_inserts_newline(true)
                .color(p.text)
                .w_full()
                .min_h(look.px(18.0) * lines)
                .padding(8.0)
                .radius(6.0)
                .fill(p.window)
                .border(1.0, p.separator)
                .focus_border(p.accent)
                .on_edit(move |s: &mut Trellis| template_field(s, metadata))
                .on_input_change(move |s: &mut Trellis, _: &mut Tx| {
                    s.edit_template(metadata, false)
                })
                .on_focus_lost(move |s: &mut Trellis, _: &mut Tx| s.edit_template(metadata, true)),
        )
        .child(
            el().pin(None, Some(4.0), Some(4.0), None)
                .child(crate::util::icon_button(
                    look,
                    &format!("{key}-reset"),
                    &icons::ROTATE_CCW,
                    t!("Reset to Default"),
                    move |s, _| {
                        *template_field(s, metadata) = TextEdit::new(default);
                        s.edit_template(metadata, true);
                    },
                )),
        )
}

fn template_section(s: &Trellis, look: &Look) -> El {
    let p = look.p;
    let store = &s.store;
    let preview = store.lib.papers.first().map(|paper| {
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
    });
    let mut c = col()
        .w_full()
        .gap(16.0)
        .child(heading(
            look,
            t!("Template"),
            t!("Customize the export template used across Trellis."),
        ))
        .child(group(look, t!("Template Body")).child(template_editor(
            look,
            "metadata-template",
            &s.settings.meta_tpl,
            14.0,
            true,
            template::DEFAULT_METADATA_TEMPLATE,
        )))
        .child(
            group(look, t!("Annotation Template"))
                .child(note(
                    look,
                    t!("How each PDF annotation is rendered in detailed exports."),
                ))
                .child(template_editor(
                    look,
                    "annotation-template",
                    &s.settings.ann_tpl,
                    6.0,
                    false,
                    template::DEFAULT_ANNOTATION_TEMPLATE,
                )),
        );
    if let Some(e) = &s.settings.template_error {
        c = c.child(
            text(e.clone())
                .font(look.ty(12.0, 400.0))
                .color(p.danger)
                .wrap(),
        );
    }
    c = c.child(
        group(look, t!("Variables"))
            .child(note(
                look,
                "{{variable}} substitutes; {{#variable}}…{{/variable}} renders only when it has a value; {{^variable}}…{{/variable}} only when it is empty.",
            ))
            .child(
                text(t!("Metadata template"))
                    .font(look.ty(11.0, 600.0))
                    .color(p.text),
            )
            .child(
                text(template::METADATA_VARIABLES.join(", "))
                    .font(mono(look))
                    .color(p.text_secondary)
                    .wrap()
                    .w_full(),
            )
            .child(
                text(t!("Annotation template"))
                    .font(look.ty(11.0, 600.0))
                    .color(p.text),
            )
            .child(
                text(template::ANNOTATION_VARIABLES.join(", "))
                    .font(mono(look))
                    .color(p.text_secondary)
                    .wrap()
                    .w_full(),
            ),
    );
    if let Some(preview) = preview {
        c = c.child(
            group(look, t!("Preview")).child(
                text(preview)
                    .font(mono(look))
                    .color(p.text_secondary)
                    .wrap()
                    .selectable(true)
                    .w_full(),
            ),
        );
    }
    c
}

type BibField = fn(&mut trellis_core::bibtex::ExportFields) -> &mut bool;

fn citation(s: &Trellis, look: &Look) -> El {
    let c = &s.store.settings.citation;
    let example = s
        .store
        .lib
        .papers
        .first()
        .map(|paper| trellis_core::citekey::expand(&c.citekey_pattern, paper));
    let f = &c.bibtex_fields;
    let checks: [(&str, &str, bool, BibField); 8] = [
        ("f-doi", "DOI", f.doi, |f| &mut f.doi),
        ("f-url", "URL", f.url, |f| &mut f.url),
        ("f-isbn", "ISBN", f.isbn, |f| &mut f.isbn),
        ("f-eprint", t!("arXiv eprint"), f.eprint, |f| &mut f.eprint),
        ("f-abstract", t!("Abstract"), f.abstract_text, |f| {
            &mut f.abstract_text
        }),
        ("f-note", t!("Notes"), f.note, |f| &mut f.note),
        ("f-keywords", t!("Tags as keywords"), f.keywords, |f| {
            &mut f.keywords
        }),
        ("f-file", t!("PDF path (file)"), f.file, |f| &mut f.file),
    ];
    let mut grid = row().w_full().flex_wrap().gap(8.0);
    for (key, label, on, field) in checks {
        grid = grid.child(el().w(240.0).child(crate::dialogs::checkbox_with(
            look,
            key,
            label,
            on,
            move |s: &mut Trellis| {
                s.set(|st| {
                    let v = field(&mut st.citation.bibtex_fields);
                    *v = !*v;
                })
            },
        )));
    }
    let cli = cli_path().display().to_string();
    let mut keys = group(look, t!("Citekeys"))
        .child(setting_row(
            look,
            t!("Pattern"),
            row()
                .gap(8.0)
                .items_center()
                .child(
                    field(look, "citekey-pattern", &s.settings.citekey, 220.0, true)
                        .on_edit(|s: &mut Trellis| &mut s.settings.citekey)
                        .on_input_change(|s: &mut Trellis, _: &mut Tx| {
                            let t = s.settings.citekey.text.trim().to_string();
                            if !t.is_empty() {
                                s.store.settings.citation.citekey_pattern = t;
                            }
                        })
                        .on_focus_lost(|s: &mut Trellis, _: &mut Tx| s.save_settings()),
                )
                .child(button(
                    look,
                    "citekey-presets",
                    t!("Presets"),
                    false,
                    |_, tx| {
                        let mut menu = PopupMenu::new();
                        for pattern in trellis_core::citekey::PATTERNS {
                            menu =
                                menu.item(PopupItem::new(pattern.to_string(), pattern.to_string()));
                        }
                        tx.popup_menu(menu, "citekey-presets", |s: &mut Trellis, picked, _| {
                            if let Some(pattern) = picked {
                                s.settings.citekey = TextEdit::new(pattern);
                                s.set(|st| st.citation.citekey_pattern = pattern.to_string());
                            }
                        });
                    },
                )),
        ))
        .child(hint(
            look,
            "{auth} {Auth} {AUTH} {year} {shortyear} {title} {Title}",
        ));
    if let Some(ex) = example {
        keys = keys.child(note(look, &tf!("Example: {example}", example = ex)));
    }
    keys = keys.child(setting_row(
        look,
        t!("Assign citekeys to new papers"),
        switch(look, "auto-citekey", c.auto_citekey, |s| {
            s.set(|st| st.citation.auto_citekey = !st.citation.auto_citekey)
        }),
    ));
    col()
        .w_full()
        .gap(16.0)
        .child(heading(
            look,
            t!("Citation & Export"),
            t!("Citekeys, BibTeX fields and note export."),
        ))
        .child(keys)
        .child(group(look, t!("BibTeX Fields")).child(grid))
        .child(
            group(look, t!("Note Export"))
                .child(setting_row(
                    look,
                    t!("Format"),
                    segmented(
                        look,
                        "export-format",
                        &[
                            (ExportFormat::Auto, t!("Automatic")),
                            (ExportFormat::Markdown, "Markdown"),
                            (ExportFormat::TextBundle, "TextBundle"),
                        ],
                        c.export_format,
                        |s, v| s.citation.export_format = v,
                    ),
                ))
                .child(hint(
                    look,
                    t!(
                        "Automatic writes .textbundle when a note carries annotation images, .md otherwise."
                    ),
                ))
                .child(setting_row(
                    look,
                    t!("Include annotations"),
                    switch(look, "include-annotations", c.include_annotations, |s| {
                        s.set(|st| {
                            st.citation.include_annotations = !st.citation.include_annotations
                        })
                    }),
                )),
        )
        .child(
            group(look, t!("Automation"))
                .child(note(
                    look,
                    t!(
                        "Shortcuts and scripts can render papers with your template through the command-line tool, and open papers with trellis:// links."
                    ),
                ))
                .child(copyable(
                    look,
                    "cli-pick",
                    format!("{cli} pick --annotations"),
                ))
                .child(copyable(
                    look,
                    "cli-render",
                    format!("{cli} render --citekey vaswani:2017"),
                ))
                .child(copyable(
                    look,
                    "cli-open",
                    "open trellis://paper/<id>".into(),
                )),
        )
}

impl Trellis {
    pub fn show_settings_section(&mut self, section: Section) {
        self.settings.section = section;
        if section == Section::Ai && matches!(self.assistant.status, Status::Unknown) {
            self.check_opencode();
        }
    }
}

/// The OpenCode tool the assistant asks through.
fn opencode_group(s: &Trellis, look: &Look) -> El {
    let p = look.p;
    let status = match &s.assistant.status {
        Status::Ready(c) => tf!("Connected, {n} models", n = c.models.len()),
        Status::Failed(_) => t!("Not connected").to_string(),
        Status::Unknown | Status::Checking => t!("Connecting…").to_string(),
    };
    let mut g = group(look, t!("Assistant"))
        .child(note(
            look,
            t!(
                "The assistant panel answers questions about your papers with your OpenCode Go subscription, through the opencode tool on this computer. Your questions and the text of the papers you add to a chat go to OpenCode and the model's provider. When web search is on, the model's searches go to the search service OpenCode uses."
            ),
        ))
        .child(setting_row(
            look,
            "OpenCode Go",
            row()
                .gap(8.0)
                .items_center()
                .child(
                    text(status)
                        .font(look.ty(12.0, 400.0))
                        .color(p.text_secondary),
                )
                .child(button(look, "opencode-check", t!("Check Again"), false, |s, _| {
                    s.check_opencode()
                })),
        ));
    if let Status::Failed(e) = &s.assistant.status {
        g = g.child(
            text(crate::assistant::explain(e))
                .font(look.ty(12.0, 400.0))
                .color(p.danger)
                .wrap()
                .w_full(),
        );
        g = match e {
            Error::Missing => g.child(row().child(button(
                look,
                "opencode-site",
                t!("Get OpenCode…"),
                false,
                |_, tx| {
                    let _ = tx.open_url(opencode::SITE);
                },
            ))),
            Error::SignIn | Error::NoPlan => {
                g.child(copyable(look, "opencode-sign-in", opencode::SIGN_IN.into()))
            }
            Error::Failed(_) => g,
        };
    }
    let chosen = s.store.settings.assistant.cli.as_ref();
    let mut place = row()
        .gap(8.0)
        .items_center()
        .child(
            text(chosen.map_or_else(
                || t!("Found automatically").to_string(),
                |c| c.display().to_string(),
            ))
            .font(look.ty(12.0, 400.0))
            .color(p.text_secondary),
        )
        .child(button(
            look,
            "opencode-choose",
            t!("Choose…"),
            false,
            |s, tx| {
                s.choose_path(tx, t!("Choose…"), false, |st, path| {
                    st.assistant.cli = Some(path)
                })
            },
        ));
    if chosen.is_some() {
        place = place.child(button(look, "opencode-auto", t!("Reset"), false, |s, _| {
            s.set(|st| st.assistant.cli = None);
        }));
    }
    g.child(setting_row(look, t!("opencode tool"), place))
}

fn ai_section(s: &Trellis, look: &Look) -> El {
    let p = look.p;
    let cli = cli_path();
    let prompt = ai::skill_prompt(&cli);
    let prompt_preview = format!("{}\n…", prompt.split("\n\n").next().unwrap_or_default());
    let mut c = col().w_full().gap(16.0).child(heading(
        look,
        t!("AI"),
        t!("Ask about your papers in Trellis, and let Claude Code, Codex and other AI agents work with your library."),
    ))
    .child(opencode_group(s, look));
    if !cli.exists() {
        c = c.child(
            text(tf!(
                "The trellis command-line tool is missing from {folder}. Reinstall Trellis, or build it with cargo build -p trellis-cli.",
                folder = cli
                    .parent()
                    .map(|d| d.display().to_string())
                    .unwrap_or_default()
            ))
            .font(look.ty(12.0, 400.0))
            .color(p.danger)
            .wrap(),
        );
    }
    let mut skill = group(look, t!("Skill"))
        .child(note(
            look,
            t!(
                "The Trellis skill teaches your agent how to work with your library: search before answering, cite with your citekeys and never invent references, give page numbers, and write literature reviews and reading notes."
            ),
        ))
        .child(note(
            look,
            t!(
                "The agent works through the trellis command-line tool, so it needs to be able to run commands. It can read, cite, highlight PDFs and give them a table of contents, write notes, tag and file papers and add new ones; it can never delete anything."
            ),
        ));
    for (i, (agent, folder)) in ai::AGENTS.iter().enumerate() {
        let installed =
            ai::skills_dir(folder).is_some_and(|d| d.join("trellis/SKILL.md").is_file());
        let cli = cli.clone();
        skill = skill.child(setting_row(
            look,
            agent,
            button(
                look,
                &format!("install-skill-{i}"),
                if installed {
                    t!("Update Skill")
                } else {
                    t!("Install Skill")
                },
                false,
                move |s, _| {
                    let saved = ai::skills_dir(folder)
                        .ok_or_else(|| "no home folder".to_string())
                        .and_then(|d| ai::install_skill(&d, &cli).map_err(|e| e.to_string()));
                    match saved {
                        Ok(file) => s.notify(tf!(
                            "Saved the skill for {agent} at {file}",
                            agent = agent,
                            file = file.display()
                        )),
                        Err(e) => s.error(tf!("Could not save the skill: {e}", e = e)),
                    }
                },
            ),
        ));
    }
    c.child(skill).child(
        group(look, t!("Other agents"))
            .child(note(
                look,
                t!(
                    "Copy this prompt and send it to your agent. The skill is inside it; the agent saves it where it keeps skills."
                ),
            ))
            .child(
                text(prompt_preview)
                    .font(mono(look))
                    .color(p.text_secondary)
                    .wrap()
                    .w_full()
                    .padding(8.0)
                    .radius(7.0)
                    .fill(p.chip),
            )
            .child(row().child(button(
                look,
                "copy-skill-prompt",
                t!("Copy Prompt"),
                true,
                move |s, tx| {
                    tx.copy(prompt.clone());
                    s.notify(t!("Copied the prompt. Paste it into your agent."));
                },
            ))),
    )
}

fn sync_section(s: &Trellis, look: &Look) -> El {
    let p = look.p;
    let settings = &s.store.settings;
    let enabled = settings.sync.enabled;
    let custom = settings.sync.folder.is_some();
    let folder = crate::sync::folder(settings);
    let st = &s.sync;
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
    let mut buttons = row().gap(8.0);
    if custom {
        buttons = buttons.child(button(
            look,
            "sync-icloud",
            t!("Use iCloud Drive"),
            false,
            |s, _| s.set(|st| st.sync.folder = None),
        ));
    }
    if let Some(f) = folder.clone().filter(|f| f.exists()) {
        buttons = buttons.child(button(
            look,
            "sync-reveal",
            t!("Show in Finder"),
            false,
            move |_, tx| {
                let _ = tx.reveal_path(&f);
            },
        ));
    }
    buttons = buttons.child(button(
        look,
        "sync-folder",
        t!("Choose…"),
        false,
        |s, tx| {
            s.choose_path(tx, t!("Use Folder"), true, |st, dir| {
                st.sync.folder = Some(dir)
            })
        },
    ));
    let mut icloud = group(look, t!("iCloud Drive"))
        .child(setting_row(
            look,
            t!("Sync this library"),
            switch(look, "sync-enabled", enabled, |s| {
                s.set(|st| st.sync.enabled = !st.sync.enabled);
                if s.store.settings.sync.enabled {
                    s.start_sync();
                }
            }),
        ))
        .child(note(
            look,
            t!(
                "Papers, notes, tags, collections, highlights and reading positions sync. PDFs are copied into the sync folder so every Mac can open them. Settings stay on each Mac."
            ),
        ))
        .child(
            row()
                .w_full()
                .gap(12.0)
                .items_center()
                .child(
                    text(
                        folder
                            .as_ref()
                            .map_or("—".to_string(), |f| f.display().to_string()),
                    )
                    .font(mono(look))
                    .color(p.text_secondary)
                    .truncate_middle()
                    .shrink()
                    .grow(1.0),
                )
                .child(buttons),
        );
    if enabled {
        let sync_now = button(look, "sync-now", t!("Sync Now"), false, |s, _| {
            s.start_sync()
        });
        icloud = icloud.child(
            row()
                .w_full()
                .gap(12.0)
                .items_center()
                .child(
                    text(status)
                        .font(look.ty(12.0, 400.0))
                        .color(if failed { p.danger } else { p.text_secondary })
                        .wrap()
                        .shrink()
                        .grow(1.0),
                )
                .child(if st.running {
                    sync_now.opacity(0.5)
                } else {
                    sync_now
                }),
        );
    }
    let mut c = col()
        .w_full()
        .gap(16.0)
        .child(heading(
            look,
            t!("Sync"),
            t!("Keep your library the same on every Mac you use, through iCloud Drive."),
        ))
        .child(icloud);
    if enabled && !st.devices.is_empty() {
        let mut devices = group(look, t!("Devices"));
        for dev in &st.devices {
            let when = chrono::DateTime::from_timestamp_millis(dev.last_sync)
                .map(|t| {
                    t.with_timezone(&chrono::Local)
                        .format("%Y-%m-%d %H:%M")
                        .to_string()
                })
                .unwrap_or_default();
            let name = if dev.this {
                tf!("{name} (this Mac)", name = dev.name)
            } else {
                dev.name.clone()
            };
            devices = devices.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_center()
                    .child(icon(&icons::LAPTOP, 15.0).color(p.text_secondary))
                    .child(text(name).font(look.body()).color(p.text).grow(1.0))
                    .child(
                        text(when)
                            .font(look.ty(12.0, 400.0))
                            .color(p.text_secondary),
                    ),
            );
        }
        c = c.child(devices);
    }
    c
}

fn backup_section(s: &Trellis, look: &Look) -> El {
    let p = look.p;
    let dir = s.store.dir.clone();
    let mut restore = group(look, t!("Backup & Restore"))
        .child(note(
            look,
            t!(
                "A backup holds the library database and settings. The PDFs are not in it: keep a copy of the PDFs folder in Trellis’s library folder too."
            ),
        ))
        .child(
            row()
                .gap(8.0)
                .child(button(
                    look,
                    "backup",
                    t!("Back Up Library…"),
                    false,
                    |s, tx| s.create_backup(tx),
                ))
                .child(button(
                    look,
                    "restore",
                    t!("Restore from Backup…"),
                    false,
                    |s, tx| s.choose_backup(tx),
                )),
        );
    if let Some(path) = &s.settings.restore {
        // Restoring replaces the library: it is asked about here, in place.
        restore = restore.child(
            col()
                .key("restore-confirm")
                .role("alertdialog")
                .w_full()
                .gap(8.0)
                .padding(12.0)
                .radius(8.0)
                .fill(p.chip)
                .child(
                    text(t!("Restore this backup?"))
                        .font(look.ty(13.0, 600.0))
                        .color(p.text),
                )
                .child(
                    text(path.display().to_string())
                        .font(mono(look))
                        .color(p.text_secondary)
                        .wrap()
                        .w_full(),
                )
                .child(note(
                    look,
                    t!(
                        "The backup will replace your library. This cannot be undone. Sync will pause. When you resume sync, records deleted before the restore can return on other devices."
                    ),
                ))
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .child(spacer())
                        .child(button(
                            look,
                            "restore-cancel",
                            t!("Cancel"),
                            false,
                            |s, _| s.settings.restore = None,
                        ))
                        .child(
                            button(look, "restore-ok", t!("Restore"), true, |s, _| {
                                s.restore_backup()
                            })
                            .fill(p.danger),
                        ),
                ),
        );
    }
    let reveal = dir.join("library.sqlite");
    col()
        .w_full()
        .gap(16.0)
        .child(heading(
            look,
            t!("Backup"),
            t!("Keep your library safe, or bring one in from Zotero."),
        ))
        .child(restore)
        .child(
            group(look, t!("Import from External Sources"))
                .child(note(
                    look,
                    t!(
                        "Zotero: select the folder containing your zotero.sqlite file. Items, collections (up to three levels), tags and PDF attachments are imported."
                    ),
                ))
                .child(row().child(button(
                    look,
                    "zotero",
                    t!("Import from Zotero…"),
                    false,
                    |s, tx| s.import_zotero(tx),
                ))),
        )
        .child(
            group(look, t!("Library Location")).child(
                row()
                    .w_full()
                    .gap(12.0)
                    .items_center()
                    .child(
                        text(dir.display().to_string())
                            .font(mono(look))
                            .color(p.text_secondary)
                            .truncate_middle()
                            .shrink()
                            .grow(1.0),
                    )
                    .child(button(
                        look,
                        "reveal-lib",
                        t!("Show in Finder"),
                        false,
                        move |_, tx| {
                            let _ = tx.reveal_path(&reveal);
                        },
                    )),
            ),
        )
}

fn nav(s: &Trellis, look: &Look, inset: f32) -> El {
    let p = look.p;
    let items: [(Section, &'static Icon, &str); 6] = [
        (Section::General, &icons::SETTINGS, t!("General")),
        (Section::Template, &icons::FILE_TEXT, t!("Template")),
        (Section::Citation, &icons::QUOTE, t!("Citation & Export")),
        (Section::Ai, &icons::SPARKLES, t!("AI")),
        (Section::Sync, &icons::CLOUD_SYNC, t!("Sync")),
        (Section::Backup, &icons::ARCHIVE, t!("Backup")),
    ];
    let mut list = col()
        .key("settings-nav")
        .role("tablist")
        .w_full()
        .h_full()
        .pt(inset.max(12.0))
        .px(8.0)
        .gap(2.0)
        .radius(12.0)
        .fill(p.sidebar)
        .window_drag();
    for (section, glyph, label) in items {
        let active = s.settings.section == section;
        let mut item = row()
            .key(format!("settings-{label}"))
            .role("tab")
            .label(label)
            .checked(active)
            .focusable(true)
            .w_full()
            .h(look.px(30.0))
            .px(8.0)
            .gap(8.0)
            .items_center()
            .radius(7.0)
            .on_press(move |s: &mut Trellis| s.show_settings_section(section))
            .child(icon(glyph, 15.0).color(if active {
                p.accent_text
            } else {
                p.text_secondary
            }))
            .child(
                text(label)
                    .font(look.body())
                    .color(if active { p.accent_text } else { p.text })
                    .a11y_hidden(),
            );
        item = if active {
            item.fill(p.sidebar_item_active)
        } else {
            item.hover(p.hover)
        };
        list = list.child(item);
    }
    el().w(200.0).h_full().padding(8.0).child(list)
}

pub fn view(s: &Trellis, look: &Look, inset: f32) -> El {
    let p = look.p;
    let body = match s.settings.section {
        Section::General => general(s, look),
        Section::Template => template_section(s, look),
        Section::Citation => citation(s, look),
        Section::Ai => ai_section(s, look),
        Section::Sync => sync_section(s, look),
        Section::Backup => backup_section(s, look),
    };
    let mut root = row()
        .key("settings")
        .w_full()
        .h_full()
        .fill(p.window)
        .child(nav(s, look, inset))
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .child(
                    row()
                        .w_full()
                        .h(44.0)
                        .px(24.0)
                        .items_center()
                        .window_drag()
                        .child(
                            text(t!("Trellis Settings"))
                                .font(look.ty(13.0, 500.0))
                                .color(p.text_secondary),
                        ),
                )
                .child(
                    col()
                        .key("settings-scroll")
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0)
                        .scroll(ScrollSpec::default())
                        .child(el().w_full().max_w(640.0).px(24.0).pb(32.0).child(body)),
                ),
        );
    if let Some(n) = crate::dialogs::notices_view(s, look) {
        root = root.child(n);
    }
    root
}
