//! The left pane: search, the library's smart lists, collections and tags.

use rune::{
    Color, El, Icon, PointerPress, ScrollSpec, Tx, col, el, icon, row, spacer, text, text_input,
};
use trellis_core::library::Filter;
use trellis_core::model::CollectionId;

use crate::icons;
use crate::state::Trellis;
use crate::theme::{Look, parse_hex};

const ROW_H: f32 = 30.0;

#[allow(clippy::too_many_arguments)]
/// A row of the sidebar: `leading` (an icon or a dot), the label and a count.
fn sidebar_row(
    s: &Trellis,
    look: &Look,
    key: String,
    leading: El,
    label: &str,
    count: usize,
    filter: Filter,
    depth: usize,
) -> El {
    let p = look.p;
    let active = s.filter == filter;
    let mut r = row()
        .key(key)
        .role("treeitem")
        .label(label.to_string())
        .focusable(true)
        .h(look.px(ROW_H))
        .mx(8.0)
        .pl(8.0 + 16.0 * depth as f32)
        .pr(8.0)
        .radius(7.0)
        .gap(8.0)
        .items_center()
        .child(leading)
        .child(
            text(label.to_string())
                .font(look.body())
                .color(if active { p.accent_text } else { p.text })
                .truncate()
                .shrink()
                .grow(1.0),
        )
        .on_press(move |s: &mut Trellis| s.set_filter(filter))
        .on_drop_files(
            move |s: &mut Trellis, paths: &[std::path::PathBuf], _: &mut Tx| {
                let (colls, tags) = match filter {
                    Filter::Collection(c) => (vec![c], vec![]),
                    Filter::Tag(t) => (vec![], vec![t]),
                    _ => (vec![], vec![]),
                };
                s.import_paths_into(paths.to_vec(), colls, tags);
            },
        );
    r = if active {
        r.fill(p.sidebar_item_active)
    } else {
        r.hover(p.hover)
    };
    if count > 0 {
        r = r.child(
            text(count.to_string())
                .font(look.ty(11.0, 400.0))
                .color(p.text_tertiary),
        );
    }
    r
}

fn leading_icon(look: &Look, i: &'static Icon, active: bool) -> El {
    let p = look.p;
    icon(i, 15.0).color(if active {
        p.accent_text
    } else {
        p.text_secondary
    })
}

fn section_header(s: &Trellis, look: &Look, title: &str, add: Option<fn(&mut Trellis)>) -> El {
    let _ = s;
    let p = look.p;
    let mut r = row()
        .w_full()
        .px(16.0)
        .pt(16.0)
        .pb(4.0)
        .items_center()
        .child(
            text(title.to_uppercase())
                .font(look.ty(11.0, 600.0))
                .color(p.text_tertiary),
        )
        .child(spacer());
    if let Some(add) = add {
        r = r.child(
            el().key(format!("add-{title}"))
                .role("button")
                .label(tf!("New {what}", what = title))
                .size(20.0, 20.0)
                .radius(5.0)
                .center()
                .hover(p.hover)
                .on_press(move |s: &mut Trellis| add(s))
                .child(icon(&icons::PLUS, 13.0).color(p.text_secondary)),
        );
    }
    r
}

fn collection_rows(s: &Trellis, look: &Look, id: CollectionId, depth: usize, out: &mut Vec<El>) {
    let p = look.p;
    let lib = &s.store.lib;
    let Some(c) = lib.collection(id) else { return };
    let children: Vec<CollectionId> = lib
        .child_collections(Some(id))
        .iter()
        .map(|c| c.id)
        .collect();
    let collapsed = s.collapsed.contains(&id);
    let active = s.filter == Filter::Collection(id);
    let chevron = if children.is_empty() {
        el().w(12.0)
    } else {
        el().key(format!("chev-{id}"))
            .role("button")
            .label(if collapsed {
                t!("Expand")
            } else {
                t!("Collapse")
            })
            .size(12.0, 12.0)
            .center()
            .on_press(move |s: &mut Trellis| {
                if !s.collapsed.remove(&id) {
                    s.collapsed.insert(id);
                }
            })
            .child(
                icon(
                    if collapsed {
                        &icons::CHEVRON_RIGHT
                    } else {
                        &icons::CHEVRON_DOWN
                    },
                    11.0,
                )
                .color(p.text_tertiary),
            )
    };
    let leading = row()
        .gap(4.0)
        .items_center()
        .child(chevron)
        .child(leading_icon(
            look,
            if active {
                &icons::FOLDER_OPEN
            } else {
                &icons::FOLDER
            },
            active,
        ));
    out.push(
        sidebar_row(
            s,
            look,
            format!("coll-{id}"),
            leading,
            &c.name,
            lib.count(Filter::Collection(id)),
            Filter::Collection(id),
            depth,
        )
        .expanded(!collapsed)
        .on_secondary_press(move |s: &mut Trellis, press: PointerPress, tx: &mut Tx| {
            crate::menus::collection_menu(s, id, press.into(), tx)
        }),
    );
    if !collapsed {
        for child in children {
            collection_rows(s, look, child, depth + 1, out);
        }
    }
}

pub fn view(s: &Trellis, look: &Look) -> El {
    let p = look.p;
    let lib = &s.store.lib;
    let smart: [(&str, &'static Icon, &str, Filter); 4] = [
        ("all", &icons::LIBRARY, t!("All Papers"), Filter::All),
        ("unfiled", &icons::INBOX, t!("Unfiled"), Filter::Unfiled),
        (
            "nodoi",
            &icons::FILE_SEARCH,
            t!("Missing DOI"),
            Filter::MissingDoi,
        ),
        (
            "nopdf",
            &icons::PAPERCLIP,
            t!("Missing PDF"),
            Filter::MissingPdf,
        ),
    ];
    let mut list = col().key("sidebar-list").w_full().pb(8.0);
    list = list.child(section_header(s, look, t!("Library"), None));
    for (key, ic, label, filter) in smart {
        list = list.child(sidebar_row(
            s,
            look,
            key.to_string(),
            leading_icon(look, ic, s.filter == filter),
            label,
            lib.count(filter),
            filter,
            0,
        ));
    }
    list = list.child(section_header(
        s,
        look,
        t!("Collections"),
        Some(|s: &mut Trellis| s.new_collection_for(None, Vec::new())),
    ));
    let mut rows = Vec::new();
    for c in lib.child_collections(None) {
        collection_rows(s, look, c.id, 0, &mut rows);
    }
    list = list.children(rows);
    list = list.child(section_header(
        s,
        look,
        t!("Tags"),
        Some(|s: &mut Trellis| s.new_tag_for(Vec::new())),
    ));
    for tag in &lib.tags {
        let tid = tag.id;
        let color = tag
            .color
            .as_deref()
            .and_then(parse_hex)
            .unwrap_or(p.text_tertiary);
        let dot = el()
            .w(15.0)
            .center()
            .child(el().size(8.0, 8.0).radius(4.0).fill(color));
        list = list.child(
            sidebar_row(
                s,
                look,
                format!("tag-{tid}"),
                dot,
                &tag.name,
                lib.count(Filter::Tag(tid)),
                Filter::Tag(tid),
                0,
            )
            .on_secondary_press(
                move |s: &mut Trellis, press: PointerPress, tx: &mut Tx| {
                    crate::menus::tag_menu(s, tid, press.into(), tx)
                },
            ),
        );
    }

    let search = row()
        .key("search-box")
        .mx(12.0)
        .mb(4.0)
        .h(look.px(28.0))
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(7.0)
        .fill(p.chip)
        .child(icon(&icons::SEARCH, 13.0).color(p.text_tertiary))
        .child(
            text_input(&s.search, look.body())
                .key("search")
                .label(t!("Search Papers"))
                .placeholder(t!("Search Papers"), p.text_tertiary)
                .single_line()
                .align_y(rune::Align::Center)
                .color(p.text)
                .grow(1.0)
                .shrink()
                .on_edit(|s: &mut Trellis| &mut s.search)
                .on_input_change(|s: &mut Trellis, _: &mut Tx| s.rebuild()),
        );
    let mut pane = col()
        .key("sidebar")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(search)
        .child(
            col()
                .key("sidebar-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list),
        );
    if let Some(prog) = &s.progress {
        let fraction = if prog.total == 0 {
            0.
        } else {
            prog.done as f32 / prog.total as f32
        };
        pane = pane.child(
            col()
                .key("progress")
                .w_full()
                .px(16.0)
                .py(12.0)
                .gap(4.0)
                .border(1.0, Color::TRANSPARENT)
                .child(
                    text(format!("{} {}/{}", prog.label, prog.done, prog.total))
                        .font(look.ty(11.0, 400.0))
                        .color(p.text_secondary),
                )
                .child(crate::util::progress_bar(
                    fraction.clamp(0.02, 1.0),
                    p.separator,
                    p.accent,
                    4.0,
                )),
        );
    }
    pane
}
