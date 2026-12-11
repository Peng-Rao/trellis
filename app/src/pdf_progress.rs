use std::path::Path;

use futures::{StreamExt, channel::mpsc};
use gpui::{
    AppContext, Context, IntoElement, ParentElement, Render, SharedString, Styled, Window, div,
};
use gpui_component::{Sizable, progress::Progress};

use crate::{theme::palette, workspace::Workspace};

pub enum PdfStage {
    Opening,
    Metadata,
    Pages { done: usize, total: usize },
}

pub type PdfReporter = mpsc::UnboundedSender<PdfStage>;

pub struct PdfRead {
    filename: SharedString,
    stage: PdfStage,
}

impl Render for PdfRead {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let (status, percent) = match self.stage {
            PdfStage::Opening => (t!("Reading PDF").to_string(), None),
            PdfStage::Metadata => (t!("Fetching metadata").to_string(), None),
            PdfStage::Pages { done, total } => (
                tf!("{done}/{total} pages", done = done, total = total),
                Some(if total == 0 {
                    100.
                } else {
                    100. * done as f32 / total as f32
                }),
            ),
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .px_4()
            .py_1()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .text_xs()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_color(p.text)
                            .child(self.filename.clone()),
                    )
                    .child(div().flex_none().text_color(p.text_secondary).child(status)),
            )
            .child(
                Progress::new("pdf-read")
                    .xsmall()
                    .color(p.accent)
                    .accessibility_label(tf!("Processing {file}", file = self.filename))
                    .value(percent.unwrap_or_default())
                    .loading(percent.is_none()),
            )
    }
}

impl Workspace {
    /// Dropping the worker's sender removes this file's progress row, including on error.
    pub fn begin_pdf_read(
        &mut self,
        path: &Path,
        stage: PdfStage,
        cx: &mut Context<Self>,
    ) -> PdfReporter {
        let filename = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned()
            .into();
        let read = cx.new(|_| PdfRead { filename, stage });
        self.pdf_reads.push(read.clone());
        cx.notify();
        let (tx, mut rx) = mpsc::unbounded();
        cx.spawn(async move |ws, cx| {
            while let Some(stage) = rx.next().await {
                read.update(cx, |read, cx| {
                    read.stage = stage;
                    cx.notify();
                });
            }
            ws.update(cx, |ws, cx| {
                ws.pdf_reads.retain(|entry| entry != &read);
                cx.notify();
            })
            .ok();
        })
        .detach();
        tx
    }
}
