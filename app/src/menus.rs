//! Context menus for papers, collections, tags and the table's columns. They
//! are the system's own menus: each item has an id, and the pick comes back to
//! a closure that acts on it.

use rune::{PopupAnchor, PopupItem, PopupMenu, Tx};
use trellis_core::library::Filter;
use trellis_core::model::{CollectionId, PaperId, TagId};

use crate::state::Trellis;
use crate::table::Col;

/// Collections in tree order with their depth, for menus.
pub fn collection_rows(lib: &trellis_core::library::Library) -> Vec<(CollectionId, String, usize)> {
    fn walk(
        lib: &trellis_core::library::Library,
        parent: Option<CollectionId>,
        depth: usize,
        out: &mut Vec<(CollectionId, String, usize)>,
    ) {
        for c in lib.child_collections(parent) {
            out.push((c.id, c.name.clone(), depth));
            walk(lib, Some(c.id), depth + 1, out);
        }
    }
    let mut out = Vec::new();
    walk(lib, None, 0, &mut out);
    out
}

fn item(id: impl Into<String>, title: &str) -> PopupItem {
    PopupItem::new(id, title)
}

/// Collections, with each one ticked when every paper is in it.
pub fn collections_submenu(s: &Trellis, ids: &[PaperId]) -> PopupMenu {
    let lib = &s.store.lib;
    let mut m = PopupMenu::new();
    let rows = collection_rows(lib);
    if rows.is_empty() {
        m = m.item(item("none", t!("No collections")).enabled(false));
    }
    for (cid, name, depth) in rows {
        let all = !ids.is_empty()
            && ids.iter().all(|id| {
                lib.paper_collections
                    .get(id)
                    .is_some_and(|cs| cs.contains(&cid))
            });
        m = m.item(
            item(
                format!("coll:{cid}:{}", if all { "off" } else { "on" }),
                &format!("{}{}", "    ".repeat(depth), name),
            )
            .checked(all),
        );
    }
    m.separator()
        .item(item("new-collection", t!("New Collection…")))
}

/// Tags, with each one ticked when every paper has it.
pub fn tags_submenu(s: &Trellis, ids: &[PaperId]) -> PopupMenu {
    let lib = &s.store.lib;
    let mut m = PopupMenu::new();
    if lib.tags.is_empty() {
        m = m.item(item("none", t!("No tags")).enabled(false));
    }
    for t in &lib.tags {
        let all = !ids.is_empty()
            && ids
                .iter()
                .all(|id| lib.paper_tags.get(id).is_some_and(|ts| ts.contains(&t.id)));
        m = m.item(
            item(
                format!("tag:{}:{}", t.id, if all { "off" } else { "on" }),
                &t.name,
            )
            .checked(all),
        );
    }
    m.separator().item(item("new-tag", t!("New Tag…")))
}

/// Applies a pick from [`collections_submenu`] or [`tags_submenu`]; false if
/// it was neither.
pub fn apply_filing(s: &mut Trellis, ids: &[PaperId], picked: &str) -> bool {
    let parts: Vec<&str> = picked.split(':').collect();
    match parts.as_slice() {
        ["coll", id, on] => {
            if let Ok(c) = CollectionId::parse_str(id) {
                s.set_collection(ids, c, *on == "on");
            }
            true
        }
        ["tag", id, on] => {
            if let Ok(t) = TagId::parse_str(id) {
                s.set_tag(ids, t, *on == "on");
            }
            true
        }
        ["new-collection"] => {
            s.new_collection_for(None, ids.to_vec());
            true
        }
        ["new-tag"] => {
            s.new_tag_for(ids.to_vec());
            true
        }
        _ => false,
    }
}

pub fn paper_menu(s: &mut Trellis, ids: Vec<PaperId>, anchor: PopupAnchor, tx: &mut Tx) {
    if ids.is_empty() {
        return;
    }
    let lib = &s.store.lib;
    let single = ids.len() == 1;
    let has_pdf = ids
        .iter()
        .filter_map(|id| lib.paper(*id))
        .any(|p| p.has_pdf());
    let rating = if single {
        lib.paper(ids[0]).map(|p| p.rating).unwrap_or(0)
    } else {
        u8::MAX
    };
    let mut rating_menu = PopupMenu::new();
    for r in (0..=5u8).rev() {
        let label = if r == 0 {
            t!("Unrated").to_string()
        } else {
            format!("{}{}", "★".repeat(r as usize), "☆".repeat(5 - r as usize))
        };
        rating_menu = rating_menu.item(item(format!("rate:{r}"), &label).checked(rating == r));
    }
    let export_menu = PopupMenu::new()
        .item(item("export-notes", t!("Markdown / TextBundle…")))
        .item(item("export-bibtex", t!("BibTeX…")))
        .item(item("export-ris", t!("RIS…")));
    let mut menu = PopupMenu::new()
        .item(item("open", t!("Open PDF")))
        .item(item("reveal", t!("Reveal in Finder")).enabled(has_pdf))
        .item(item("ask", t!("Ask Assistant")));
    if single {
        menu = menu.item(item(
            "replace",
            if has_pdf {
                t!("Replace PDF…")
            } else {
                t!("Attach PDF…")
            },
        ));
    }
    let menu = menu
        .separator()
        .item(item("refresh", t!("Refresh Metadata")))
        .item(item("rename", t!("Rename PDF")).enabled(has_pdf))
        .item(item("organize", t!("Organize PDF")).enabled(has_pdf))
        .separator()
        .submenu(t!("Collections"), collections_submenu(s, &ids))
        .submenu(t!("Tags"), tags_submenu(s, &ids))
        .submenu(t!("Rating"), rating_menu)
        .separator()
        .item(item("copy-md", t!("Copy as Markdown")))
        .item(item("copy-bib", t!("Copy BibTeX")))
        .item(item("copy-ris", t!("Copy RIS")))
        .item(item("copy-key", t!("Copy Citekey")))
        .submenu(t!("Export"), export_menu)
        .separator()
        .item(
            item(
                "delete",
                if single {
                    t!("Delete Paper…")
                } else {
                    t!("Delete Papers…")
                },
            )
            .destructive(true),
        );
    tx.popup_menu(menu, anchor, move |s: &mut Trellis, picked, tx: &mut Tx| {
        let Some(picked) = picked else { return };
        let ids = ids.clone();
        match picked {
            "open" => s.open_pdfs(&ids, tx),
            "reveal" => s.reveal_pdfs(&ids, tx),
            "ask" => s.ask_about(&ids, tx),
            "replace" => s.replace_pdf(ids[0], tx),
            "refresh" => s.refresh_metadata(ids),
            "rename" => s.rename_pdfs(&ids),
            "organize" => s.organize_pdfs(&ids),
            "copy-md" => s.copy_markdown(&ids, tx),
            "copy-bib" => s.copy_bibtex(&ids, tx),
            "copy-ris" => s.copy_ris(&ids, tx),
            "copy-key" => s.copy_citekeys(&ids, tx),
            "export-notes" => s.export_notes(ids, tx),
            "export-bibtex" => s.export_bibtex(ids, tx),
            "export-ris" => s.export_ris(ids, tx),
            "delete" => s.confirm_delete(ids),
            other => {
                if let Some(r) = other.strip_prefix("rate:").and_then(|r| r.parse().ok()) {
                    s.set_rating(&ids, r);
                } else {
                    apply_filing(s, &ids, other);
                }
            }
        }
    });
}

pub fn collection_menu(s: &mut Trellis, id: CollectionId, anchor: PopupAnchor, tx: &mut Tx) {
    let lib = &s.store.lib;
    let include = lib.collection(id).is_some_and(|c| c.include_children);
    let has_parent = lib.collection(id).is_some_and(|c| c.parent.is_some());
    let can_nest = lib.collection_depth(id) < trellis_core::model::MAX_COLLECTION_DEPTH;
    let mut menu = PopupMenu::new()
        .item(item("sub", t!("New Subcollection…")).enabled(can_nest))
        .item(item("rename", t!("Rename…")))
        .item(item("include", t!("Show Papers from Subcollections")).checked(include));
    if has_parent {
        menu = menu.item(item("top", t!("Move to Top Level")));
    }
    let menu = menu
        .item(item("bibtex", t!("Export BibTeX…")))
        .separator()
        .item(item("delete", t!("Delete Collection…")).destructive(true));
    tx.popup_menu(
        menu,
        anchor,
        move |s: &mut Trellis, picked, tx: &mut Tx| match picked {
            Some("sub") => s.new_collection_for(Some(id), Vec::new()),
            Some("rename") => s.rename_collection(id),
            Some("include") => s.set_include_children(id, !include),
            Some("top") => s.move_collection(id, None, usize::MAX),
            Some("bibtex") => {
                let ids = s.papers_in(Filter::Collection(id));
                s.export_bibtex(ids, tx)
            }
            Some("delete") => s.confirm_delete_collection(id),
            _ => {}
        },
    );
}

/// The colours a tag can have, named for the menu.
pub const TAG_COLORS: [(&str, &str); 8] = [
    ("Red", "#FF3B30"),
    ("Orange", "#FF9500"),
    ("Yellow", "#FFCC00"),
    ("Green", "#34C759"),
    ("Teal", "#00C7BE"),
    ("Blue", "#007AFF"),
    ("Purple", "#AF52DE"),
    ("Gray", "#8E8E93"),
];

pub fn tag_menu(s: &mut Trellis, id: TagId, anchor: PopupAnchor, tx: &mut Tx) {
    let current = s.store.lib.tag(id).and_then(|t| t.color.clone());
    let mut colors = PopupMenu::new();
    for (name, hex) in TAG_COLORS {
        colors = colors.item(
            item(format!("color:{hex}"), crate::i18n::t(name))
                .checked(current.as_deref() == Some(hex)),
        );
    }
    let colors = colors.item(item("color:", t!("None")).checked(current.is_none()));
    let menu = PopupMenu::new()
        .item(item("rename", t!("Rename…")))
        .submenu(t!("Color"), colors)
        .separator()
        .item(item("delete", t!("Delete Tag…")).destructive(true));
    tx.popup_menu(
        menu,
        anchor,
        move |s: &mut Trellis, picked, _| match picked {
            Some("rename") => s.rename_tag(id),
            Some("delete") => s.confirm_delete_tag(id),
            Some(other) => {
                if let Some(hex) = other.strip_prefix("color:") {
                    s.set_tag_color(id, (!hex.is_empty()).then(|| hex.to_string()));
                }
            }
            None => {}
        },
    );
}

/// Right-clicking the header offers the columns.
pub fn columns_menu(s: &mut Trellis, anchor: PopupAnchor, tx: &mut Tx) {
    let mut menu = PopupMenu::new().item(item("label", t!("Columns")).enabled(false));
    for col in Col::ALL.into_iter().filter(|c| *c != Col::Title) {
        menu = menu.item(item(col.key(), col.name()).checked(s.columns.contains(&col)));
    }
    tx.popup_menu(menu, anchor, |s: &mut Trellis, picked, _| {
        if let Some(col) = picked.and_then(Col::from_key) {
            s.toggle_column(col);
        }
    });
}
