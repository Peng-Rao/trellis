use gpui::{Action, App, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType};

gpui::actions!(
    trellis,
    [
        About,
        OpenSettings,
        Quit,
        Hide,
        HideOthers,
        ShowAll,
        Minimize,
        Zoom,
        ImportFiles,
        AddByDoi,
        ManualAdd,
        ExportNotes,
        ExportBibtex,
        ExportRis,
        CopyMarkdown,
        CopyBibtex,
        CopyRis,
        CopyCitekey,
        OpenPdf,
        QuickLook,
        RevealPdf,
        ReplacePdf,
        RefreshMetadata,
        RenamePdf,
        OrganizePdf,
        DeletePapers,
        SelectAllPapers,
        FocusSearch,
        ToggleSidebar,
        ToggleInspector,
        NewCollection,
        NewTag,
        ShowHelp,
        CloseTab,
        NextTab,
        PrevTab,
        ShowLibrary,
        Undo,
        Redo,
        Cut,
        Copy,
        Paste,
        SelectAll,
    ]
);

/// ⌘ on macOS, Ctrl on Linux and Windows.
const SECONDARY: &str = if cfg!(target_os = "macos") {
    "cmd"
} else {
    "ctrl"
};

/// A binding whose `secondary-` stands for [`SECONDARY`]. (GPUI only resolves
/// `secondary` when told the OS, which `KeyBinding::new` is not.) The few
/// strings this builds live for the whole run, so they are leaked.
fn bind<A: Action>(keys: &str, action: A, context: Option<&str>) -> KeyBinding {
    let keys: &'static str = Box::leak(keys.replace("secondary", SECONDARY).into_boxed_str());
    KeyBinding::new(keys, action, context)
}

/// Key bindings. Paper actions are scoped to the table so typing in a field
/// never deletes or opens a paper.
pub fn bindings() -> Vec<KeyBinding> {
    let mut bindings = vec![
        bind("secondary-,", OpenSettings, None),
        bind("secondary-q", Quit, None),
        bind("secondary-m", Minimize, None),
        bind("secondary-o", ImportFiles, None),
        bind("secondary-shift-d", AddByDoi, None),
        bind("secondary-n", ManualAdd, None),
        bind("secondary-e", ExportNotes, None),
        bind("secondary-shift-b", ExportBibtex, None),
        bind("secondary-shift-c", CopyMarkdown, None),
        bind("secondary-alt-c", CopyBibtex, None),
        bind("secondary-f", FocusSearch, None),
        bind("secondary-alt-s", ToggleSidebar, None),
        bind("secondary-alt-i", ToggleInspector, None),
        bind("secondary-shift-n", NewCollection, None),
        bind("secondary-r", RefreshMetadata, None),
        bind("secondary-shift-r", RevealPdf, None),
        bind("secondary-w", CloseTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PrevTab, None),
        bind("secondary-shift-]", NextTab, None),
        bind("secondary-shift-[", PrevTab, None),
        bind("secondary-1", ShowLibrary, None),
        KeyBinding::new("enter", OpenPdf, Some("PaperTable")),
        KeyBinding::new("space", QuickLook, Some("PaperTable")),
        KeyBinding::new("backspace", DeletePapers, Some("PaperTable")),
        KeyBinding::new("delete", DeletePapers, Some("PaperTable")),
        bind("secondary-backspace", DeletePapers, Some("PaperTable")),
        bind("secondary-a", SelectAllPapers, Some("PaperTable")),
    ];
    if cfg!(target_os = "macos") {
        bindings.extend([
            KeyBinding::new("cmd-h", Hide, None),
            KeyBinding::new("cmd-alt-h", HideOthers, None),
        ]);
    }
    bindings
}

pub fn menus() -> Vec<Menu> {
    let menu = |name: &str, items: Vec<MenuItem>| Menu {
        name: name.to_string().into(),
        items,
        disabled: false,
    };
    vec![
        menu(
            "Trellis",
            vec![
                MenuItem::action("About Trellis", About),
                MenuItem::separator(),
                MenuItem::action("Settings…", OpenSettings),
                MenuItem::separator(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action("Hide Trellis", Hide),
                MenuItem::action("Hide Others", HideOthers),
                MenuItem::action("Show All", ShowAll),
                MenuItem::separator(),
                MenuItem::action("Quit Trellis", Quit),
            ],
        ),
        menu(
            "File",
            vec![
                MenuItem::action("Import Files…", ImportFiles),
                MenuItem::action("Add via DOI…", AddByDoi),
                MenuItem::action("Manual Add…", ManualAdd),
                MenuItem::separator(),
                MenuItem::action("New Collection…", NewCollection),
                MenuItem::action("New Tag…", NewTag),
                MenuItem::separator(),
                MenuItem::action("Export Notes…", ExportNotes),
                MenuItem::action("Export BibTeX…", ExportBibtex),
                MenuItem::action("Export RIS…", ExportRis),
                MenuItem::separator(),
                MenuItem::action("Close Tab", CloseTab),
            ],
        ),
        menu(
            "Edit",
            vec![
                MenuItem::os_action("Undo", Undo, OsAction::Undo),
                MenuItem::os_action("Redo", Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("Cut", Cut, OsAction::Cut),
                MenuItem::os_action("Copy", Copy, OsAction::Copy),
                MenuItem::os_action("Paste", Paste, OsAction::Paste),
                MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
                MenuItem::separator(),
                MenuItem::action("Find", FocusSearch),
            ],
        ),
        menu(
            "View",
            vec![
                MenuItem::action("Toggle Sidebar", ToggleSidebar),
                MenuItem::action("Toggle Inspector", ToggleInspector),
                MenuItem::separator(),
                MenuItem::action("Show Library", ShowLibrary),
                MenuItem::action("Show Previous Tab", PrevTab),
                MenuItem::action("Show Next Tab", NextTab),
            ],
        ),
        menu(
            "Paper",
            vec![
                MenuItem::action("Open PDF", OpenPdf),
                MenuItem::action("Quick Look", QuickLook),
                MenuItem::action("Reveal in Finder", RevealPdf),
                MenuItem::action("Replace PDF…", ReplacePdf),
                MenuItem::separator(),
                MenuItem::action("Refresh Metadata", RefreshMetadata),
                MenuItem::action("Rename PDF", RenamePdf),
                MenuItem::action("Organize PDF", OrganizePdf),
                MenuItem::separator(),
                MenuItem::action("Copy as Markdown", CopyMarkdown),
                MenuItem::action("Copy BibTeX", CopyBibtex),
                MenuItem::action("Copy RIS", CopyRis),
                MenuItem::action("Copy Citekey", CopyCitekey),
                MenuItem::separator(),
                MenuItem::action("Delete", DeletePapers),
            ],
        ),
        menu(
            "Window",
            vec![
                MenuItem::action("Minimize", Minimize),
                MenuItem::action("Zoom", Zoom),
            ],
        ),
        menu("Help", vec![MenuItem::action("Trellis Help", ShowHelp)]),
    ]
}

pub fn install_app_actions(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &Minimize, cx| {
        if let Some(w) = cx.active_window() {
            w.update(cx, |_, window, _| window.minimize_window()).ok();
        }
    });
    cx.on_action(|_: &Zoom, cx| {
        if let Some(w) = cx.active_window() {
            w.update(cx, |_, window, _| window.zoom_window()).ok();
        }
    });
}
