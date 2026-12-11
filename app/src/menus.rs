//! Context menus for papers, collections and tags.

use gpui::{App, Entity, Window};
use gpui_component::menu::{PopupMenu, PopupMenuItem};
use trellis_core::model::{CollectionId, PaperId, TagId};

use crate::library::Library;
use crate::workspace::Workspace;

/// A menu item that runs `f` on the workspace.
fn item(
    label: impl Into<gpui::SharedString>,
    ws: &Entity<Workspace>,
    f: impl Fn(&mut Workspace, &mut Window, &mut gpui::Context<Workspace>) + 'static,
) -> PopupMenuItem {
    let ws = ws.clone();
    PopupMenuItem::new(label).on_click(move |_, window, cx| {
        ws.update(cx, |ws, cx| f(ws, window, cx));
    })
}

fn checked_item(
    label: impl Into<gpui::SharedString>,
    checked: bool,
    ws: &Entity<Workspace>,
    f: impl Fn(&mut Workspace, &mut Window, &mut gpui::Context<Workspace>) + 'static,
) -> PopupMenuItem {
    item(label, ws, f).checked(checked)
}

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

pub fn paper_menu(
    menu: PopupMenu,
    ws: Entity<Workspace>,
    ids: Vec<PaperId>,
    window: &mut Window,
    cx: &mut App,
) -> PopupMenu {
    let library = Library::global(cx);
    let lib = &library.read(cx).store.lib;
    let single = ids.len() == 1;
    let has_pdf = ids
        .iter()
        .filter_map(|id| lib.paper(*id))
        .any(|p| p.has_pdf());

    let collections = collection_rows(lib);
    let in_all = |c: CollectionId| {
        ids.iter().all(|id| {
            lib.paper_collections
                .get(id)
                .is_some_and(|cs| cs.contains(&c))
        })
    };
    let tags: Vec<(TagId, String, bool)> = lib
        .tags
        .iter()
        .map(|t| {
            let all = ids
                .iter()
                .all(|id| lib.paper_tags.get(id).is_some_and(|ts| ts.contains(&t.id)));
            (t.id, t.name.clone(), all)
        })
        .collect();
    let rating = if single {
        lib.paper(ids[0]).map(|p| p.rating).unwrap_or(0)
    } else {
        u8::MAX
    };

    let coll_menu = {
        let ws = ws.clone();
        let ids = ids.clone();
        let collections: Vec<_> = collections
            .iter()
            .map(|(id, name, depth)| (*id, name.clone(), *depth, in_all(*id)))
            .collect();
        PopupMenu::build(window, cx, move |mut m, _, _| {
            if collections.is_empty() {
                m = m.item(PopupMenuItem::label(t!("No collections")));
            }
            for (cid, name, depth, checked) in &collections {
                let ids = ids.clone();
                let cid = *cid;
                let on = *checked;
                let label = format!("{}{}", "    ".repeat(*depth), name);
                m = m.item(checked_item(label, on, &ws, move |ws, _, cx| {
                    ws.set_collection(&ids, cid, !on, cx)
                }));
            }
            m = m.separator();
            let ids2 = ids.clone();
            m.item(item(t!("New Collection…"), &ws, move |ws, window, cx| {
                ws.new_collection_for(None, ids2.clone(), window, cx)
            }))
        })
    };

    let tag_menu = {
        let ws = ws.clone();
        let ids = ids.clone();
        PopupMenu::build(window, cx, move |mut m, _, _| {
            if tags.is_empty() {
                m = m.item(PopupMenuItem::label(t!("No tags")));
            }
            for (tid, name, checked) in &tags {
                let ids = ids.clone();
                let tid = *tid;
                let on = *checked;
                m = m.item(checked_item(name.clone(), on, &ws, move |ws, _, cx| {
                    ws.set_tag(&ids, tid, !on, cx)
                }));
            }
            m = m.separator();
            let ids2 = ids.clone();
            m.item(item(t!("New Tag…"), &ws, move |ws, window, cx| {
                ws.new_tag_for(ids2.clone(), window, cx)
            }))
        })
    };

    let rating_menu = {
        let ws = ws.clone();
        let ids = ids.clone();
        PopupMenu::build(window, cx, move |mut m, _, _| {
            for r in (0..=5u8).rev() {
                let ids = ids.clone();
                let label = if r == 0 {
                    t!("Unrated").to_string()
                } else {
                    format!("{}{}", "★".repeat(r as usize), "☆".repeat(5 - r as usize))
                };
                m = m.item(checked_item(label, rating == r, &ws, move |ws, _, cx| {
                    ws.set_rating(&ids, r, cx)
                }));
            }
            m
        })
    };

    let export_menu = {
        let ws = ws.clone();
        let ids = ids.clone();
        PopupMenu::build(window, cx, move |m, _, _| {
            let (a, b, c) = (ids.clone(), ids.clone(), ids.clone());
            m.item(item(
                t!("Markdown / TextBundle…"),
                &ws,
                move |ws, window, cx| ws.export_notes(a.clone(), window, cx),
            ))
            .item(item(t!("BibTeX…"), &ws, move |ws, window, cx| {
                ws.export_bibtex(b.clone(), window, cx)
            }))
            .item(item(t!("RIS…"), &ws, move |ws, window, cx| {
                ws.export_ris(c.clone(), window, cx)
            }))
        })
    };

    let i = ids.clone();
    let mut menu = menu
        .item(item(t!("Open PDF"), &ws, {
            let i = i.clone();
            move |ws, window, cx| ws.open_pdfs(&i, window, cx)
        }))
        .item(
            item(t!("Quick Look"), &ws, {
                let i = i.clone();
                move |ws, window, cx| ws.quick_look(&i, window, cx)
            })
            .disabled(!has_pdf),
        )
        .item(
            item(t!("Reveal in Finder"), &ws, {
                let i = i.clone();
                move |ws, window, cx| ws.reveal_pdfs(&i, window, cx)
            })
            .disabled(!has_pdf),
        );
    if single {
        let id = ids[0];
        menu = menu.item(item(
            if has_pdf {
                t!("Replace PDF…")
            } else {
                t!("Attach PDF…")
            },
            &ws,
            move |ws, window, cx| ws.replace_pdf(id, window, cx),
        ));
    }
    menu.separator()
        .item(item(t!("Refresh Metadata"), &ws, {
            let i = i.clone();
            move |ws, window, cx| ws.refresh_metadata(i.clone(), window, cx)
        }))
        .item(
            item(t!("Rename PDF"), &ws, {
                let i = i.clone();
                move |ws, window, cx| ws.rename_pdfs(&i, window, cx)
            })
            .disabled(!has_pdf),
        )
        .item(
            item(t!("Organize PDF"), &ws, {
                let i = i.clone();
                move |ws, window, cx| ws.organize_pdfs(&i, window, cx)
            })
            .disabled(!has_pdf),
        )
        .separator()
        .item(PopupMenuItem::submenu(t!("Collections"), coll_menu))
        .item(PopupMenuItem::submenu(t!("Tags"), tag_menu))
        .item(PopupMenuItem::submenu(t!("Rating"), rating_menu))
        .separator()
        .item(item(t!("Copy as Markdown"), &ws, {
            let i = i.clone();
            move |ws, window, cx| ws.copy_markdown(&i, window, cx)
        }))
        .item(item(t!("Copy BibTeX"), &ws, {
            let i = i.clone();
            move |ws, window, cx| ws.copy_bibtex(&i, window, cx)
        }))
        .item(item(t!("Copy RIS"), &ws, {
            let i = i.clone();
            move |ws, window, cx| ws.copy_ris(&i, window, cx)
        }))
        .item(item(t!("Copy Citekey"), &ws, {
            let i = i.clone();
            move |ws, window, cx| ws.copy_citekeys(&i, window, cx)
        }))
        .item(PopupMenuItem::submenu(t!("Export"), export_menu))
        .separator()
        .item(item(
            if single {
                t!("Delete Paper…")
            } else {
                t!("Delete Papers…")
            },
            &ws,
            move |ws, window, cx| ws.confirm_delete(i.clone(), window, cx),
        ))
}

pub fn collection_menu(
    menu: PopupMenu,
    ws: Entity<Workspace>,
    id: CollectionId,
    cx: &mut App,
) -> PopupMenu {
    let library = Library::global(cx);
    let lib = &library.read(cx).store.lib;
    let include = lib.collection(id).is_some_and(|c| c.include_children);
    let has_parent = lib.collection(id).is_some_and(|c| c.parent.is_some());
    let can_nest = lib.collection_depth(id) < trellis_core::model::MAX_COLLECTION_DEPTH;
    let mut menu = menu
        .item(
            item(t!("New Subcollection…"), &ws, move |ws, window, cx| {
                ws.new_collection_for(Some(id), Vec::new(), window, cx)
            })
            .disabled(!can_nest),
        )
        .item(item(t!("Rename…"), &ws, move |ws, window, cx| {
            ws.rename_collection(id, window, cx)
        }))
        .item(checked_item(
            t!("Show Papers from Subcollections"),
            include,
            &ws,
            move |ws, _, cx| ws.set_include_children(id, !include, cx),
        ));
    if has_parent {
        menu = menu.item(item(t!("Move to Top Level"), &ws, move |ws, _, cx| {
            ws.move_collection(id, None, usize::MAX, cx)
        }));
    }
    menu.item(item(t!("Export BibTeX…"), &ws, move |ws, window, cx| {
        let ids = ws.papers_in(trellis_core::library::Filter::Collection(id), cx);
        ws.export_bibtex(ids, window, cx)
    }))
    .separator()
    .item(item(
        t!("Delete Collection…"),
        &ws,
        move |ws, window, cx| ws.confirm_delete_collection(id, window, cx),
    ))
}

pub fn tag_menu(menu: PopupMenu, ws: Entity<Workspace>, id: TagId, cx: &mut App) -> PopupMenu {
    let library = Library::global(cx);
    let current = library
        .read(cx)
        .store
        .lib
        .tag(id)
        .and_then(|t| t.color.clone());
    let mut menu = menu
        .item(item(t!("Rename…"), &ws, move |ws, window, cx| {
            ws.rename_tag(id, window, cx)
        }))
        .separator()
        .item(PopupMenuItem::label(t!("Color")));
    for (name, hex) in TAG_COLORS {
        let checked = current.as_deref() == Some(hex);
        menu = menu.item(checked_item(
            crate::i18n::t(name),
            checked,
            &ws,
            move |ws, _, cx| ws.set_tag_color(id, Some(hex.to_string()), cx),
        ));
    }
    menu.item(checked_item(
        t!("None"),
        current.is_none(),
        &ws,
        move |ws, _, cx| ws.set_tag_color(id, None, cx),
    ))
    .separator()
    .item(item(t!("Delete Tag…"), &ws, move |ws, window, cx| {
        ws.confirm_delete_tag(id, window, cx)
    }))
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
