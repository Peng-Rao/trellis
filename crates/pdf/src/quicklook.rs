//! Space-bar previews in the system Quick Look panel.
//!
//! The panel normally finds its data source through the responder chain, which
//! a GPUI window does not take part in. Setting the data source directly works
//! for an app that owns the panel while it is open; the panel only re-asks the
//! chain when key windows change, so the source is set again on every toggle.
//!
//! Opening the panel, or pointing it at another file, loads the preview in a
//! nested run loop that also runs the main dispatch queue. GPUI runs its tasks
//! from that queue and panics if one starts while the app is already borrowed,
//! as it is inside a key handler. So `show` only queues the work on the main
//! queue, where it runs after the handler has returned.

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{NSInteger, NSString, NSURL};
use objc2_quick_look_ui::{QLPreviewItem, QLPreviewPanel, QLPreviewPanelDataSource};

#[derive(Default)]
struct Ivars {
    paths: RefCell<Vec<PathBuf>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "TrellisQuickLookSource"]
    #[ivars = Ivars]
    struct Source;

    unsafe impl NSObjectProtocol for Source {}

    unsafe impl QLPreviewPanelDataSource for Source {
        #[unsafe(method(numberOfPreviewItemsInPreviewPanel:))]
        unsafe fn number_of_items(&self, _panel: Option<&QLPreviewPanel>) -> NSInteger {
            self.ivars().paths.borrow().len() as NSInteger
        }

        #[unsafe(method_id(previewPanel:previewItemAtIndex:))]
        unsafe fn item_at(
            &self,
            _panel: Option<&QLPreviewPanel>,
            index: NSInteger,
        ) -> Option<Retained<ProtocolObject<dyn QLPreviewItem>>> {
            // The macro wraps this body, so `?` is not available here.
            let paths = self.ivars().paths.borrow();
            let path = usize::try_from(index).ok().and_then(|i| paths.get(i));
            path.map(|path| {
                let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
                ProtocolObject::from_retained(url)
            })
        }
    }
);

impl Source {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars::default());
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    static SOURCE: RefCell<Option<Retained<Source>>> = const { RefCell::new(None) };
}

fn panel() -> Option<(MainThreadMarker, Retained<QLPreviewPanel>)> {
    let mtm = MainThreadMarker::new()?;
    let panel = unsafe { QLPreviewPanel::sharedPreviewPanel(mtm) }?;
    Some((mtm, panel))
}

pub fn is_visible() -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let exists = unsafe { QLPreviewPanel::sharedPreviewPanelExists(mtm) };
    exists && panel().is_some_and(|(_, p)| p.isVisible())
}

/// Shows `path` in the panel, or closes the panel if it is already open.
pub fn toggle(path: &Path) {
    if is_visible() {
        close();
    } else {
        show(path);
    }
}

/// Shows `path` in the panel once the current event has been handled.
pub fn show(path: &Path) {
    let path = path.to_path_buf();
    DispatchQueue::main().exec_async(move || show_now(&path));
}

fn show_now(path: &Path) {
    let Some((mtm, panel)) = panel() else {
        return;
    };
    SOURCE.with(|cell| {
        let mut cell = cell.borrow_mut();
        let source = cell.get_or_insert_with(|| Source::new(mtm));
        *source.ivars().paths.borrow_mut() = vec![path.to_path_buf()];
        unsafe {
            panel.setDataSource(Some(ProtocolObject::from_ref(&**source)));
            panel.reloadData();
            panel.setCurrentPreviewItemIndex(0);
        }
    });
    panel.makeKeyAndOrderFront(None);
}

/// Points an open panel at another file, as selection moves in the table.
pub fn update_if_visible(path: &Path) {
    if is_visible() {
        show(path);
    }
}

pub fn close() {
    if let Some((_, panel)) = panel() {
        panel.orderOut(None);
    }
}
