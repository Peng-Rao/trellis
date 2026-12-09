//! PDF tabs beside the library, as in Zotero: each open paper gets a tab
//! rendered by gpui-pdf, and the page it shows is saved as the paper's
//! reading progress.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext, Context, Entity, Focusable, InteractiveElement, IntoElement,
    MouseButton, ParentElement, SharedString, StatefulInteractiveElement, Styled, Task, WeakEntity,
    Window, WindowControlArea, div, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::progress::Progress;
use gpui_component::{Disableable, Sizable, Size};
use gpui_pdf::{PdfStyle, PdfView};
use trellis_core::model::{PaperId, ReadingPosition};

use crate::theme::{Palette, palette};
use crate::util::{icon, notify_error};
use crate::workspace::Workspace;

/// Height of the title bar that holds the tabs. `main.rs` places the traffic
/// lights so they sit centred in it.
pub const TITLE_BAR_H: f32 = 40.;
/// Where the first tab starts, clear of the traffic lights.
const TABS_LEFT: f32 = 84.;
/// How often an open tab's page is read back from the viewer.
const TRACK_EVERY: Duration = Duration::from_millis(300);
/// How often to retry restoring the saved page while the viewer lays out.
const RESUME_EVERY: Duration = Duration::from_millis(50);

pub struct ReaderTab {
    pub paper: PaperId,
    pub path: PathBuf,
    pub title: SharedString,
    pub view: Entity<PdfView>,
    /// The page the viewer last showed, once the saved page has been restored.
    pub position: Option<ReadingPosition>,
    _track: Task<()>,
}

/// The viewer reads its colors at paint time, outside any GPUI context, so the
/// workspace copies the palette in here every frame.
#[derive(Clone, Default)]
pub struct SharedPdfStyle(Rc<Cell<PdfStyle>>);

impl SharedPdfStyle {
    pub fn update(&self, p: &Palette) {
        self.0.set(PdfStyle {
            bg: p.content,
            border: p.separator,
            placeholder_bg: p.hover,
            placeholder_fg: p.text_tertiary,
            header_fg: p.text,
            header_muted: p.text_secondary,
        });
    }
}

fn reading_position(view: &PdfView) -> Option<ReadingPosition> {
    let page = view.current_page()?;
    Some(ReadingPosition {
        page: u32::try_from(page + 1).ok()?,
        total: u32::try_from(view.page_count()).ok()?,
    })
}

impl Workspace {
    pub fn active_reader_tab(&self) -> Option<&ReaderTab> {
        let id = self.active_reader?;
        self.reader_tabs.iter().find(|t| t.paper == id)
    }

    /// Opens the paper's PDF in a tab, or brings its tab forward.
    pub fn open_reader(&mut self, id: PaperId, window: &mut Window, cx: &mut Context<Self>) {
        let lib = &self.library.read(cx).store.lib;
        let Some(paper) = lib.paper(id) else { return };
        let Some(path) = paper.pdf_path.clone().filter(|p| p.is_file()) else {
            notify_error(window, cx, "The PDF file is missing.");
            return;
        };
        let title: SharedString = if paper.title.trim().is_empty() {
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
                .into()
        } else {
            paper.title.clone().into()
        };
        let saved = lib.reading_positions.get(&id).copied();

        if let Some(tab) = self.reader_tabs.iter().find(|t| t.paper == id) {
            if tab.path == path {
                self.activate_reader(Some(id), window, cx);
                return;
            }
            // The paper's PDF was replaced since the tab opened.
            self.close_reader(id, window, cx);
        }

        let style = self.pdf_style.clone();
        let external = path.clone();
        let ws = cx.weak_entity();
        let view = cx.new(|cx| {
            let mut view = PdfView::new(
                path.clone(),
                Rc::new(move || style.0.get()),
                Rc::new(|| 1.0),
                cx,
            );
            view.set_on_open_external(Rc::new(move |_, _| {
                std::process::Command::new("open")
                    .arg(&external)
                    .spawn()
                    .ok();
            }));
            crate::highlights::connect(&mut view, ws, id, cx);
            view
        });
        let track = self.track_reading(id, path.clone(), view.downgrade(), saved, cx);
        self.reader_tabs.push(ReaderTab {
            paper: id,
            path,
            title,
            view,
            position: None,
            _track: track,
        });
        self.sync_highlights(id, cx);
        self.activate_reader(Some(id), window, cx);
    }

    /// Polls the viewer for its page: restores the saved page once the viewer
    /// has laid out, then records every page change.
    fn track_reading(
        &self,
        id: PaperId,
        path: PathBuf,
        view: WeakEntity<PdfView>,
        saved: Option<ReadingPosition>,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        cx.spawn(async move |ws, cx| {
            let mut resume = saved.filter(|p| p.page > 1).map(|p| p.page as usize - 1);
            // Like Zotero, show the outline beside a PDF that has one.
            let mut show_outline = true;
            loop {
                let wait = if resume.is_some() {
                    RESUME_EVERY
                } else {
                    TRACK_EVERY
                };
                cx.background_executor().timer(wait).await;
                let Ok(pos) = view.update(cx, |view, cx| {
                    view.current_page()?;
                    if std::mem::take(&mut show_outline) && view.has_outline() {
                        view.toggle_toc(cx);
                    }
                    if let Some(page) = resume.take() {
                        view.go_to_page(page, cx);
                        return None;
                    }
                    reading_position(view)
                }) else {
                    break;
                };
                if let Some(pos) = pos
                    && ws
                        .update(cx, |ws, cx| ws.note_reading_position(id, &path, pos, cx))
                        .is_err()
                {
                    break;
                }
            }
        })
    }

    fn note_reading_position(
        &mut self,
        id: PaperId,
        path: &Path,
        pos: ReadingPosition,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.reader_tabs.iter_mut().find(|t| t.paper == id)
            && tab.position != Some(pos)
        {
            tab.position = Some(pos);
            cx.notify();
        }
        let lib = &self.library.read(cx).store.lib;
        if lib.paper(id).and_then(|p| p.pdf_path.as_deref()) == Some(path)
            && lib.reading_positions.get(&id) != Some(&pos)
        {
            self.library.update(cx, |l, cx| {
                l.mutate(cx, |s| s.save_reading_position(id, pos));
            });
        }
    }

    pub fn close_reader(&mut self, id: PaperId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.reader_tabs.iter().position(|t| t.paper == id) else {
            return;
        };
        let tab = self.reader_tabs.remove(ix);
        // Save the page shown right now rather than the last poll's, but only
        // once the saved page has been restored, so it is never overwritten by
        // page 1.
        if tab.position.is_some()
            && let Some(pos) = reading_position(tab.view.read(cx))
        {
            self.note_reading_position(id, &tab.path, pos, cx);
        }
        tab.view.update(cx, |v, cx| v.release(window, cx));
        if self.active_reader == Some(id) {
            let next = self
                .reader_tabs
                .get(ix)
                .or_else(|| ix.checked_sub(1).and_then(|i| self.reader_tabs.get(i)))
                .map(|t| t.paper);
            self.activate_reader(next, window, cx);
        }
        cx.notify();
    }

    pub fn close_active_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.active_reader {
            self.close_reader(id, window, cx);
        }
    }

    /// Shows a paper's tab, or the library with `None`.
    pub fn activate_reader(
        &mut self,
        id: Option<PaperId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active_reader = id.filter(|id| self.reader_tabs.iter().any(|t| t.paper == *id));
        match self.active_reader_tab() {
            Some(tab) => window.focus(&tab.view.focus_handle(cx), cx),
            None => window.focus(&self.focus_handle(cx), cx),
        }
        cx.notify();
    }

    /// Steps through the tabs, the library first, wrapping at either end.
    pub fn cycle_reader(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let order: Vec<Option<PaperId>> = std::iter::once(None)
            .chain(self.reader_tabs.iter().map(|t| Some(t.paper)))
            .collect();
        let at = order
            .iter()
            .position(|t| *t == self.active_reader)
            .unwrap_or(0);
        let next = if forward {
            (at + 1) % order.len()
        } else {
            (at + order.len() - 1) % order.len()
        };
        self.activate_reader(order[next], window, cx);
    }

    /// Closes tabs whose paper was deleted or lost its PDF.
    pub fn close_stale_readers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lib = &self.library.read(cx).store.lib;
        let stale: Vec<PaperId> = self
            .reader_tabs
            .iter()
            .filter(|t| lib.paper(t.paper).is_none_or(|p| p.pdf_path.is_none()))
            .map(|t| t.paper)
            .collect();
        for id in stale {
            self.close_reader(id, window, cx);
        }
    }

    /// The window's title bar: traffic lights, then the library tab (named
    /// after the collection being shown), then one tab per open PDF.
    pub fn render_tab_strip(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let library_active = self.active_reader.is_none();
        let mut strip = div()
            .id("reader-tabs")
            .h(px(TITLE_BAR_H))
            .flex_none()
            .flex()
            .items_center()
            .gap_1()
            .pl(px(TABS_LEFT))
            .pr_2()
            .bg(p.sidebar)
            .border_b_1()
            .border_color(p.separator)
            .window_control_area(WindowControlArea::Drag)
            .child(
                tab_shell("tab-library", library_active, &p)
                    .flex_none()
                    .w(px(200.))
                    .pr_2p5()
                    .child(
                        icon("folder")
                            .size(px(14.))
                            .flex_none()
                            .text_color(p.accent_text),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(self.view_title(cx)),
                    )
                    .on_click(
                        cx.listener(|ws, _, window, cx| ws.activate_reader(None, window, cx)),
                    ),
            );
        for tab in &self.reader_tabs {
            strip = strip.child(self.render_tab(tab, &p, cx));
        }
        strip
    }

    fn render_tab(&self, tab: &ReaderTab, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let id = tab.paper;
        let active = self.active_reader == Some(id);
        let percent = tab.position.map(ReadingPosition::percent);
        let title = tab.title.clone();
        tab_shell(SharedString::from(format!("tab-{id}")), active, p)
            .relative()
            .flex_1()
            .min_w(px(96.))
            .max_w(px(240.))
            .child(
                icon("file-text")
                    .size(px(14.))
                    .flex_none()
                    .text_color(if active {
                        p.accent_text
                    } else {
                        p.text_secondary
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(tab.title.clone()),
            )
            .child(
                Button::new(SharedString::from(format!("close-{id}")))
                    .ghost()
                    .xsmall()
                    .icon(icon("x"))
                    .tooltip("Close Tab")
                    .on_click(cx.listener(move |ws, _, window, cx| {
                        cx.stop_propagation();
                        ws.close_reader(id, window, cx);
                    })),
            )
            // How far into the paper you are, as a hairline along the tab's foot.
            .when_some(percent, |d, percent| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .bottom_0()
                        .h(px(2.))
                        .w(gpui::relative(percent as f32 / 100.))
                        .bg(p.accent.opacity(if active { 0.9 } else { 0.5 })),
                )
            })
            .tooltip(move |window, cx| {
                gpui_component::tooltip::Tooltip::new(title.clone()).build(window, cx)
            })
            .on_click(
                cx.listener(move |ws, _, window, cx| ws.activate_reader(Some(id), window, cx)),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(move |ws, _, window, cx| ws.close_reader(id, window, cx)),
            )
            .into_any_element()
    }

    /// The active tab's viewer above its reading-progress bar.
    pub fn render_reader(&self, tab: &ReaderTab, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        // Read the viewer directly so the bar follows scrolling frame by frame;
        // the saved progress catches up on the next poll.
        let live = reading_position(tab.view.read(cx)).filter(|_| tab.position.is_some());
        let pos = live.or(tab.position);
        let percent = pos.map(ReadingPosition::percent).unwrap_or(0);
        let label = match pos {
            Some(pos) => format!("Page {} of {}", pos.page, pos.total),
            None => "Opening…".into(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(p.content)
            .child(div().flex_1().min_h_0().child(tab.view.clone()))
            .child(
                div()
                    .h(px(30.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap_3()
                    .pl_2()
                    .pr_4()
                    .border_t_1()
                    .border_color(p.separator)
                    .text_xs()
                    .text_color(p.text_secondary)
                    .child({
                        let view = tab.view.clone();
                        Button::new("toggle-outline")
                            .ghost()
                            .xsmall()
                            .icon(icon("list-tree"))
                            .tooltip("Toggle Outline")
                            .disabled(!tab.view.read(cx).has_outline())
                            .on_click(move |_, _, cx| view.update(cx, |v, cx| v.toggle_toc(cx)))
                    })
                    .child(div().flex_none().w(px(110.)).child(label))
                    .child(
                        div().flex_1().min_w_0().child(
                            Progress::new("reading-progress")
                                .with_size(Size::XSmall)
                                .value(percent as f32)
                                .color(p.accent)
                                .accessibility_label(format!("Reading progress for {}", tab.title)),
                        ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(40.))
                            .text_right()
                            .child(format!("{percent}%")),
                    ),
            )
    }
}

fn tab_shell(
    id: impl Into<gpui::ElementId>,
    active: bool,
    p: &Palette,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id.into())
        .h(px(28.))
        .flex()
        .items_center()
        .gap_1p5()
        .pl_2p5()
        .pr_1()
        .rounded(px(6.))
        .overflow_hidden()
        .text_size(px(12.5))
        .cursor_pointer()
        .map(|d| {
            if active {
                d.bg(p.sidebar_item_active).text_color(p.text)
            } else {
                d.text_color(p.text_secondary).hover(|s| s.bg(p.hover))
            }
        })
}
