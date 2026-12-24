//! The menu bar and the keyboard shortcuts. Each command is listed once: the
//! native menus take their items from it, and keys the menus did not take
//! (Linux has no menu bar) are matched against it in `on_key`.

use rune::{Chord, Key, KeyEvent, MenuItem, Tx};

use crate::state::Trellis;

pub struct Command {
    /// The menu it is in; `None` is the app menu.
    pub menu: Option<&'static str>,
    pub title: &'static str,
    /// `mod` is ⌘ on macOS and Ctrl elsewhere.
    pub keys: Option<&'static str>,
    pub run: fn(&mut Trellis, &mut Tx),
    /// A line above it in its menu.
    pub separator_before: bool,
    /// A focused text field takes the key first (its own ⌘Z), the command
    /// only when nothing else does.
    pub keys_first: bool,
}

const fn cmd(
    menu: Option<&'static str>,
    title: &'static str,
    keys: Option<&'static str>,
    run: fn(&mut Trellis, &mut Tx),
) -> Command {
    Command {
        menu,
        title,
        keys,
        run,
        separator_before: false,
        keys_first: false,
    }
}

const fn keys_first(mut c: Command) -> Command {
    c.keys_first = true;
    c
}

const fn sep(mut c: Command) -> Command {
    c.separator_before = true;
    c
}

/// Every command, in menu order. Titles are English: menus translate them.
pub fn commands() -> Vec<Command> {
    let file = Some("File");
    let edit = Some("Edit");
    let view = Some("View");
    let paper = Some("Paper");
    let help = Some("Help");
    vec![
        cmd(None, "Settings…", Some("mod+,"), |s, tx| {
            s.open_settings(tx)
        }),
        cmd(file, "Import Files…", Some("mod+o"), |s, tx| {
            s.import_files_prompt(tx)
        }),
        cmd(file, "Add via DOI…", Some("mod+shift+d"), |s, _| {
            s.add_by_doi()
        }),
        cmd(file, "Manual Add…", Some("mod+n"), |s, _| {
            s.open_manual_add()
        }),
        sep(cmd(
            file,
            "New Collection…",
            Some("mod+shift+n"),
            |s, _| s.new_collection_for(None, Vec::new()),
        )),
        cmd(file, "New Tag…", None, |s, _| s.new_tag_for(Vec::new())),
        sep(cmd(file, "Export Notes…", Some("mod+e"), |s, tx| {
            let ids = s.selection_or_view();
            s.export_notes(ids, tx)
        })),
        cmd(file, "Export BibTeX…", Some("mod+shift+b"), |s, tx| {
            let ids = s.selection_or_view();
            s.export_bibtex(ids, tx)
        }),
        cmd(file, "Export RIS…", None, |s, tx| {
            let ids = s.selection_or_view();
            s.export_ris(ids, tx)
        }),
        sep(cmd(file, "Close Tab", Some("mod+w"), |s, tx| {
            if s.active_tab.is_some() {
                s.close_active_reader();
            } else {
                tx.close_window();
            }
        })),
        keys_first(cmd(edit, "Undo", Some("mod+z"), |s, tx| {
            if !tx.text_focused() {
                s.undo()
            }
        })),
        keys_first(cmd(edit, "Redo", Some("mod+shift+z"), |s, tx| {
            if !tx.text_focused() {
                s.redo()
            }
        })),
        sep(cmd(edit, "Find", Some("mod+f"), |s, tx| s.focus_search(tx))),
        cmd(view, "Toggle Sidebar", Some("mod+alt+s"), |s, _| {
            s.toggle_sidebar()
        }),
        cmd(view, "Toggle Inspector", Some("mod+alt+i"), |s, _| {
            s.toggle_inspector()
        }),
        cmd(view, "Toggle Assistant", Some("mod+alt+a"), |s, tx| {
            s.toggle_assistant(tx)
        }),
        sep(cmd(view, "Show Library", Some("mod+1"), |s, _| {
            s.activate_reader(None)
        })),
        cmd(view, "Show Previous Tab", Some("mod+shift+["), |s, _| {
            s.cycle_reader(false)
        }),
        cmd(view, "Show Next Tab", Some("mod+shift+]"), |s, _| {
            s.cycle_reader(true)
        }),
        cmd(paper, "Open PDF", None, |s, tx| {
            let ids = s.selection.clone();
            s.open_pdfs(&ids, tx)
        }),
        cmd(paper, "Reveal in Finder", Some("mod+shift+r"), |s, tx| {
            let ids = s.selection.clone();
            s.reveal_pdfs(&ids, tx)
        }),
        cmd(paper, "Replace PDF…", None, |s, tx| {
            if let Some(id) = s.primary() {
                s.replace_pdf(id, tx)
            }
        }),
        sep(cmd(paper, "Refresh Metadata", Some("mod+r"), |s, _| {
            let ids = s.selection.clone();
            s.refresh_metadata(ids)
        })),
        cmd(paper, "Rename PDF", None, |s, _| {
            let ids = s.selection.clone();
            s.rename_pdfs(&ids)
        }),
        cmd(paper, "Organize PDF", None, |s, _| {
            let ids = s.selection.clone();
            s.organize_pdfs(&ids)
        }),
        sep(cmd(
            paper,
            "Copy as Markdown",
            Some("mod+shift+c"),
            |s, tx| {
                let ids = s.selection.clone();
                s.copy_markdown(&ids, tx)
            },
        )),
        cmd(paper, "Copy BibTeX", Some("mod+alt+c"), |s, tx| {
            let ids = s.selection.clone();
            s.copy_bibtex(&ids, tx)
        }),
        cmd(paper, "Copy RIS", None, |s, tx| {
            let ids = s.selection.clone();
            s.copy_ris(&ids, tx)
        }),
        cmd(paper, "Copy Citekey", None, |s, tx| {
            let ids = s.selection.clone();
            s.copy_citekeys(&ids, tx)
        }),
        sep(cmd(paper, "Delete", None, |s, _| {
            let ids = s.selection.clone();
            s.confirm_delete(ids)
        })),
        cmd(help, "Trellis Help", None, |s, tx| s.open_help(tx)),
    ]
}

/// The menu bar, from [`commands`], titles translated.
pub fn menu_items() -> Vec<MenuItem<Trellis>> {
    let mut items = vec![
        MenuItem::about(t!("About Trellis"), |s: &mut Trellis, _| {
            s.modal = Some(crate::state::Modal::About)
        })
        .id("about"),
    ];
    for (i, c) in commands().into_iter().enumerate() {
        let place = |item: MenuItem<Trellis>| match c.menu {
            Some(menu) => item.menu(crate::i18n::t(menu)),
            None => item,
        };
        if c.separator_before {
            items.push(place(MenuItem::separator()));
        }
        let mut item = MenuItem::new(crate::i18n::t(c.title), c.run).id(format!("cmd-{i}"));
        if let Some(keys) = c.keys
            && let Ok(shortcut) = keys.parse()
        {
            item = item.key_equivalent(shortcut);
        }
        if c.keys_first {
            item = item.keys_first();
        }
        items.push(place(item));
    }
    items
}

/// Keys nothing else took: the commands' shortcuts, then the table's own.
pub fn on_key(s: &mut Trellis, ev: &KeyEvent, tx: &mut Tx) -> bool {
    for c in commands() {
        if let Some(keys) = c.keys
            && let Ok(chord) = keys.parse::<Chord>()
            && chord.matches_tx(ev, tx)
        {
            (c.run)(s, tx);
            return true;
        }
    }
    if s.modal.is_some() || tx.text_focused() || s.active_tab.is_some() {
        return false;
    }
    if s.active_tab.is_some() {
        let is = |keys: &str| keys.parse::<Chord>().is_ok_and(|c| c.matches_tx(ev, tx));
        let done = if is("mod+=") || is("mod+shift+=") {
            s.with_active_reader(|r| r.zoom_in())
        } else if is("mod+-") {
            s.with_active_reader(|r| r.zoom_out())
        } else if is("mod+0") {
            s.with_active_reader(|r| r.set_fit(trellis_reader::Fit::Width))
        } else {
            false
        };
        if done {
            return true;
        }
    }
    match ev.key {
        Key::Backspace | Key::Delete if !s.selection.is_empty() => {
            let ids = s.selection.clone();
            s.confirm_delete(ids);
            true
        }
        _ => false,
    }
}

impl Trellis {
    /// ⌘F: the library's search, or the PDF's in a reader tab.
    pub fn focus_search(&mut self, tx: &mut Tx) {
        if self.active_tab.is_some() {
            self.toggle_reader_search(tx);
            return;
        }
        if !self.sidebar.is_open() {
            self.sidebar.set_open(true);
        }
        tx.focus("search", true);
    }
}
