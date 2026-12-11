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
                MenuItem::action(t!("About Trellis"), About),
                MenuItem::separator(),
                MenuItem::action(t!("Settings…"), OpenSettings),
                MenuItem::separator(),
                MenuItem::os_submenu(t!("Services"), SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action(t!("Hide Trellis"), Hide),
                MenuItem::action(t!("Hide Others"), HideOthers),
                MenuItem::action(t!("Show All"), ShowAll),
                MenuItem::separator(),
                MenuItem::action(t!("Quit Trellis"), Quit),
            ],
        ),
        menu(
            t!("File"),
            vec![
                MenuItem::action(t!("Import Files…"), ImportFiles),
                MenuItem::action(t!("Add via DOI…"), AddByDoi),
                MenuItem::action(t!("Manual Add…"), ManualAdd),
                MenuItem::separator(),
                MenuItem::action(t!("New Collection…"), NewCollection),
                MenuItem::action(t!("New Tag…"), NewTag),
                MenuItem::separator(),
                MenuItem::action(t!("Export Notes…"), ExportNotes),
                MenuItem::action(t!("Export BibTeX…"), ExportBibtex),
                MenuItem::action(t!("Export RIS…"), ExportRis),
                MenuItem::separator(),
                MenuItem::action(t!("Close Tab"), CloseTab),
            ],
        ),
        menu(
            t!("Edit"),
            vec![
                MenuItem::os_action(t!("Undo"), Undo, OsAction::Undo),
                MenuItem::os_action(t!("Redo"), Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action(t!("Cut"), Cut, OsAction::Cut),
                MenuItem::os_action(t!("Copy"), Copy, OsAction::Copy),
                MenuItem::os_action(t!("Paste"), Paste, OsAction::Paste),
                MenuItem::os_action(t!("Select All"), SelectAll, OsAction::SelectAll),
                MenuItem::separator(),
                MenuItem::action(t!("Find"), FocusSearch),
            ],
        ),
        menu(
            t!("View"),
            vec![
                MenuItem::action(t!("Toggle Sidebar"), ToggleSidebar),
                MenuItem::action(t!("Toggle Inspector"), ToggleInspector),
                MenuItem::separator(),
                MenuItem::action(t!("Show Library"), ShowLibrary),
                MenuItem::action(t!("Show Previous Tab"), PrevTab),
                MenuItem::action(t!("Show Next Tab"), NextTab),
            ],
        ),
        menu(
            t!("Paper"),
            vec![
                MenuItem::action(t!("Open PDF"), OpenPdf),
                MenuItem::action(t!("Quick Look"), QuickLook),
                MenuItem::action(t!("Reveal in Finder"), RevealPdf),
                MenuItem::action(t!("Replace PDF…"), ReplacePdf),
                MenuItem::separator(),
                MenuItem::action(t!("Refresh Metadata"), RefreshMetadata),
                MenuItem::action(t!("Rename PDF"), RenamePdf),
                MenuItem::action(t!("Organize PDF"), OrganizePdf),
                MenuItem::separator(),
                MenuItem::action(t!("Copy as Markdown"), CopyMarkdown),
                MenuItem::action(t!("Copy BibTeX"), CopyBibtex),
                MenuItem::action(t!("Copy RIS"), CopyRis),
                MenuItem::action(t!("Copy Citekey"), CopyCitekey),
                MenuItem::separator(),
                MenuItem::action(t!("Delete"), DeletePapers),
            ],
        ),
        menu(
            t!("Window"),
            vec![
                MenuItem::action(t!("Minimize"), Minimize),
                MenuItem::action(t!("Zoom"), Zoom),
            ],
        ),
        menu(
            t!("Help"),
            vec![MenuItem::action(t!("Trellis Help"), ShowHelp)],
        ),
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
