//! `Trellis --pick`: a small search window for Shortcuts and scripts. The
//! chosen paper, rendered with the user's template, goes to stdout.

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyBinding, ParentElement, Render, StatefulInteractiveElement,
    Styled, Subscription, TitlebarOptions, Window, WindowBounds, WindowOptions, div, px, size,
};
use gpui_component::Root;
use gpui_component::input::{Input, InputEvent, InputState};
use trellis_core::library::{Filter, Sort};
use trellis_core::model::PaperId;
use trellis_core::store::Store;

use crate::theme::{palette, scaled};

gpui::actions!(picker, [PickerUp, PickerDown, PickerChoose, PickerCancel]);

pub struct Picker {
    store: Store,
    annotations: bool,
    query: Entity<InputState>,
    results: Vec<PaperId>,
    selected: usize,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl Picker {
    fn new(store: Store, annotations: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(t!("Search papers")));
        let subs =
            vec![cx.subscribe_in(
                &query,
                window,
                |this, input, ev: &InputEvent, _, cx| match ev {
                    InputEvent::Change => {
                        let q = input.read(cx).value().to_string();
                        this.results = this.store.lib.view(Filter::All, &q, Sort::default());
                        this.results.truncate(200);
                        this.selected = 0;
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => this.choose(cx),
                    _ => {}
                },
            )];
        query.update(cx, |q, cx| q.focus(window, cx));
        let mut results = store.lib.view(
            Filter::All,
            "",
            Sort {
                key: trellis_core::library::SortKey::DateAdded,
                ascending: false,
            },
        );
        results.truncate(200);
        Self {
            store,
            annotations,
            query,
            results,
            selected: 0,
            focus: cx.focus_handle(),
            _subs: subs,
        }
    }

    fn choose(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.results.get(self.selected).copied() else {
            return;
        };
        let Some(p) = self.store.lib.paper(id) else {
            return;
        };
        let anns = self.store.annotations(id);
        match trellis_core::export::render(
            p,
            &self.store.lib,
            &anns,
            &self.store.settings,
            self.annotations,
            trellis_core::export::Images::Omit,
        ) {
            Ok(r) => {
                print!("{}", r.markdown);
                cx.quit();
            }
            Err(e) => {
                eprintln!("template error: {e}");
                std::process::exit(1);
            }
        }
    }
}

impl Focusable for Picker {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let selected = self.selected;
        let rows = self.results.iter().enumerate().filter_map(|(i, id)| {
            let paper = self.store.lib.paper(*id)?;
            let active = i == selected;
            Some(
                div()
                    .id(("pick", i))
                    .px_3()
                    .py_1()
                    .rounded(px(6.))
                    .when(active, |d| d.bg(p.selection).text_color(p.on_selection))
                    .child(
                        div()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .font_weight(FontWeight::MEDIUM)
                            .child(paper.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(scaled(11.))
                            .text_color(if active {
                                p.on_selection
                            } else {
                                p.text_secondary
                            })
                            .child(format!(
                                "{}{}",
                                paper.authors_short(),
                                paper.year.map(|y| format!(" · {y}")).unwrap_or_default()
                            )),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = i;
                        this.choose(cx);
                    })),
            )
        });
        div()
            .key_context("Picker")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &PickerUp, _, cx| {
                this.selected = this.selected.saturating_sub(1);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PickerDown, _, cx| {
                this.selected = (this.selected + 1).min(this.results.len().saturating_sub(1));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &PickerChoose, _, cx| this.choose(cx)))
            .on_action(|_: &PickerCancel, _, _| std::process::exit(1))
            .size_full()
            .flex()
            .flex_col()
            .bg(p.window)
            .text_color(p.text)
            .text_size(scaled(13.))
            .child(
                div()
                    .h(px(28.))
                    .window_control_area(gpui::WindowControlArea::Drag),
            )
            .child(div().px_3().pb_2().child(Input::new(&self.query)))
            .child(
                div()
                    .id("pick-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .pb_2()
                    .children(rows),
            )
    }
}

pub fn run(store: Store, annotations: bool, cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", PickerUp, Some("Picker")),
        KeyBinding::new("down", PickerDown, Some("Picker")),
        KeyBinding::new("enter", PickerChoose, Some("Picker")),
        KeyBinding::new("escape", PickerCancel, Some("Picker")),
    ]);
    let options = WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(t!("Choose a Paper").into()),
            appears_transparent: true,
            traffic_light_position: Some(gpui::point(px(10.), px(9.))),
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(560.), px(440.)),
            cx,
        ))),
        ..Default::default()
    };
    let opening = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| Picker::new(store, annotations, window, cx));
        cx.new(|cx| Root::new(view, window, cx))
    });
    cx.spawn(async move |_| {
        if let Err(e) = opening.await {
            eprintln!("Trellis could not open the picker: {e}");
            std::process::exit(1);
        }
    })
    .detach();
    cx.activate(true);
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            std::process::exit(1);
        }
    })
    .detach();
}
