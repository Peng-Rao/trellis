//! A native PDFKit reading window. PDFView owns scrolling, selection and zoom.

use block2::RcBlock;
use objc2::{
    MainThreadMarker, MainThreadOnly,
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{
    NSBackingStoreType, NSEventModifierFlags, NSWindow, NSWindowButton, NSWindowStyleMask,
    NSWindowWillCloseNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSPoint, NSRect, NSSize, NSString};
use objc2_pdf_kit::{PDFDisplayMode, PDFView, PDFViewPageChangedNotification};
use std::{path::Path, ptr::NonNull};
use trellis_core::model::ReadingPosition;

pub enum ReaderEvent {
    Page(ReadingPosition),
    Closed,
}

pub struct Reader {
    window: Retained<NSWindow>,
    observers: [Retained<ProtocolObject<dyn NSObjectProtocol>>; 2],
}

fn position(view: &PDFView) -> Option<ReadingPosition> {
    unsafe {
        let doc = view.document()?;
        let page = view.currentPage()?;
        let index = doc.indexForPage(&page);
        let total = doc.pageCount();
        if index >= total {
            return None;
        }
        Some(ReadingPosition {
            page: (index + 1).try_into().ok()?,
            total: total.try_into().ok()?,
        })
    }
}

impl Reader {
    pub fn open(
        path: &Path,
        title: &str,
        resume_page: u32,
        report: impl Fn(ReaderEvent) + Clone + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let mtm = MainThreadMarker::new().ok_or("The reader requires the main thread")?;
        let doc = super::macos::open(path)?;
        let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(760., 720.));
        unsafe {
            let count = doc.pageCount();
            if count == 0 || doc.isLocked() {
                return Err("The PDF is empty or locked.".into());
            }
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Resizable
                    | NSWindowStyleMask::Miniaturizable,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            if let Some(close) = window.standardWindowButton(NSWindowButton::CloseButton) {
                close.setKeyEquivalent(&NSString::from_str("w"));
                close.setKeyEquivalentModifierMask(NSEventModifierFlags::Command);
            }
            let view = PDFView::initWithFrame(PDFView::alloc(mtm), frame);
            window.setContentView(Some(&view));
            view.setDisplayMode(PDFDisplayMode::SinglePageContinuous);
            view.setDocument(Some(&doc));
            view.setAutoScales(true);
            window.setTitle(&NSString::from_str(title));
            window.center();
            window.makeKeyAndOrderFront(None);
            window.makeFirstResponder(Some(&view));
            let page = (resume_page.saturating_sub(1) as usize).min(count - 1);
            if let Some(page) = doc.pageAtIndex(page) {
                view.goToPage(&page);
            }

            let center = NSNotificationCenter::defaultCenter();
            let on_page = report.clone();
            let changed = RcBlock::new(move |note: NonNull<NSNotification>| {
                if let Some(view) = note
                    .as_ref()
                    .object()
                    .and_then(|o| o.downcast::<PDFView>().ok())
                    && let Some(pos) = position(&view)
                {
                    on_page(ReaderEvent::Page(pos));
                }
            });
            let page_token = center.addObserverForName_object_queue_usingBlock(
                Some(PDFViewPageChangedNotification),
                Some(&view),
                None,
                &changed,
            );
            if let Some(pos) = position(&view) {
                report(ReaderEvent::Page(pos));
            }
            let closed =
                RcBlock::new(move |_: NonNull<NSNotification>| report(ReaderEvent::Closed));
            let close_token = center.addObserverForName_object_queue_usingBlock(
                Some(NSWindowWillCloseNotification),
                Some(&window),
                None,
                &closed,
            );
            Ok(Self {
                window,
                observers: [page_token, close_token],
            })
        }
    }

    pub fn show(&self) {
        self.window.makeKeyAndOrderFront(None);
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let center = NSNotificationCenter::defaultCenter();
        unsafe {
            for token in &self.observers {
                center.removeObserver((**token).as_ref());
            }
            if self.window.isVisible() || self.window.isMiniaturized() {
                self.window.close();
            }
        }
    }
}
