//! User preferences, stored as TOML beside the library database.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::bibtex::ExportFields;
use crate::citekey::DEFAULT_PATTERN;
use crate::template::{DEFAULT_ANNOTATION_TEMPLATE, DEFAULT_METADATA_TEMPLATE};

/// `~/Library/Application Support/Trellis`, or `$TRELLIS_DATA_DIR` so the dev
/// build and tests never touch a real library.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("TRELLIS_DATA_DIR") {
        return PathBuf::from(dir);
    }
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Trellis")
}

pub fn database_path(dir: &Path) -> PathBuf {
    dir.join("library.sqlite")
}

pub fn settings_path(dir: &Path) -> PathBuf {
    dir.join("settings.toml")
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OrganizeMode {
    #[default]
    Copy,
    Move,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrganizeScheme {
    /// Straight into the target folder.
    Flat,
    #[default]
    Year,
    Collection,
    AuthorInitial,
}

impl OrganizeScheme {
    pub const ALL: [OrganizeScheme; 4] = [
        OrganizeScheme::Flat,
        OrganizeScheme::Year,
        OrganizeScheme::Collection,
        OrganizeScheme::AuthorInitial,
    ];

    pub fn label(self) -> &'static str {
        match self {
            OrganizeScheme::Flat => "No subfolders",
            OrganizeScheme::Year => "By year",
            OrganizeScheme::Collection => "By collection",
            OrganizeScheme::AuthorInitial => "By first author's initial",
        }
    }
}

pub const MIN_FONT_SIZE: u8 = 11;
pub const DEFAULT_FONT_SIZE: u8 = 13;
pub const MAX_FONT_SIZE: u8 = 17;

fn read_font_size<'de, D: serde::Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let size = i64::deserialize(d)?;
    Ok(size.clamp(MIN_FONT_SIZE.into(), MAX_FONT_SIZE.into()) as u8)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    /// An application bundle path; `None` opens PDFs with the system default.
    pub pdf_reader: Option<PathBuf>,
    pub appearance: Appearance,
    /// Base interface size in logical pixels, independent of PDF zoom.
    #[serde(deserialize_with = "read_font_size")]
    pub font_size: u8,
    pub organize_enabled: bool,
    pub organize_on_import: bool,
    pub organize_dir: Option<PathBuf>,
    pub organize_mode: OrganizeMode,
    pub organize_scheme: OrganizeScheme,
    pub rename_on_import: bool,
    pub rename_template: String,
    pub delete_pdf_with_paper: bool,
    /// The interface language: "system", or a code such as "zh-CN".
    pub language: String,
}

impl Default for General {
    fn default() -> Self {
        Self {
            pdf_reader: None,
            appearance: Appearance::System,
            font_size: DEFAULT_FONT_SIZE,
            organize_enabled: false,
            organize_on_import: false,
            organize_dir: None,
            organize_mode: OrganizeMode::Copy,
            organize_scheme: OrganizeScheme::Year,
            rename_on_import: false,
            rename_template: "{auth}_{year}_{title}".to_string(),
            delete_pdf_with_paper: false,
            language: "system".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Templates {
    pub metadata: String,
    pub annotation: String,
}

impl Default for Templates {
    fn default() -> Self {
        Self {
            metadata: DEFAULT_METADATA_TEMPLATE.to_string(),
            annotation: DEFAULT_ANNOTATION_TEMPLATE.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    /// `.textbundle` when the note carries images, `.md` otherwise.
    #[default]
    Auto,
    Markdown,
    TextBundle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Citation {
    pub citekey_pattern: String,
    /// Assign a citekey to papers that have none when they are added.
    pub auto_citekey: bool,
    pub bibtex_fields: ExportFields,
    pub export_format: ExportFormat,
    pub include_annotations: bool,
}

impl Default for Citation {
    fn default() -> Self {
        Self {
            citekey_pattern: DEFAULT_PATTERN.to_string(),
            auto_citekey: true,
            bibtex_fields: ExportFields::default(),
            export_format: ExportFormat::Auto,
            include_annotations: true,
        }
    }
}

/// Window and table state remembered between launches.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Interface {
    pub hidden_columns: Vec<String>,
    pub column_widths: Vec<(String, f32)>,
    pub sort_column: String,
    pub sort_ascending: bool,
    /// What the sidebar had selected: a [`crate::library::Filter`]'s key.
    pub selected: String,
    pub sidebar_visible: bool,
    pub inspector_visible: bool,
    pub assistant_visible: bool,
    /// The inspector's tab: 0 the metadata, 1 the annotations.
    pub inspector_tab: usize,
    /// Collections folded in the sidebar.
    pub collapsed: Vec<crate::model::CollectionId>,
    /// The papers whose PDFs are open in tabs, and the one shown; `None` is
    /// the library.
    pub open_tabs: Vec<crate::model::PaperId>,
    pub active_tab: Option<crate::model::PaperId>,
    /// Whether PDFs open with their contents and their notes beside them,
    /// when they have any.
    pub reader_outline: bool,
    pub reader_notes: bool,
    /// The main window as it was last left.
    pub window: Option<WindowState>,
    pub sidebar_width: Option<f32>,
    pub inspector_width: Option<f32>,
    pub assistant_width: Option<f32>,
    /// How the last PDF was zoomed; new PDF tabs open the same way.
    pub pdf_fit: PdfFit,
    /// The zoom when `pdf_fit` is `None`; 1.0 is 100%.
    pub pdf_zoom: f32,
}

/// The PDF viewer's automatic zoom.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PdfFit {
    /// A fixed zoom, `pdf_zoom`.
    #[default]
    None,
    /// The page fills the viewer's width.
    Width,
    /// The whole page fits in the viewer.
    Page,
}

/// Where the main window was and how big: its frame's top left and its
/// content's size, in the desktop's physical pixels divided by `scale`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub fullscreen: bool,
    /// The display's UUID; a missing display falls back to the main one.
    #[serde(default)]
    pub display: Option<String>,
    /// Physical pixels per point on the window's display. Saved by Trellis
    /// 0.3 and later; an older entry without it is not restored.
    #[serde(default)]
    pub scale: Option<f64>,
}

impl Default for Interface {
    fn default() -> Self {
        Self {
            hidden_columns: vec!["note".into(), "date_added".into()],
            column_widths: Vec::new(),
            sort_column: "title".into(),
            sort_ascending: true,
            selected: "all".into(),
            sidebar_visible: true,
            inspector_visible: true,
            assistant_visible: false,
            inspector_tab: 0,
            collapsed: Vec::new(),
            open_tabs: Vec::new(),
            active_tab: None,
            reader_outline: true,
            reader_notes: true,
            window: None,
            sidebar_width: None,
            inspector_width: None,
            assistant_width: None,
            pdf_fit: PdfFit::None,
            pdf_zoom: 1.0,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub general: General,
    pub templates: Templates,
    pub citation: Citation,
    pub interface: Interface,
    pub sync: Sync,
    pub assistant: Assistant,
}

/// The assistant panel, which asks through the `opencode` tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Assistant {
    /// The id of the model to ask; empty for OpenCode's own default.
    pub model: String,
    /// Where `opencode` is; `None` looks where its installers put it.
    pub cli: Option<PathBuf>,
    /// Whether the model may search the web.
    pub web_search: bool,
}

impl Default for Assistant {
    fn default() -> Self {
        Self {
            model: String::new(),
            cli: None,
            web_search: true,
        }
    }
}

/// Syncing the library between computers through a shared folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sync {
    pub enabled: bool,
    /// `None` uses `Trellis` in iCloud Drive.
    pub folder: Option<PathBuf>,
}

impl Settings {
    /// Missing or unreadable settings fall back to defaults; an unreadable file
    /// is kept aside as `settings.toml.broken` rather than overwritten.
    pub fn load(dir: &Path) -> Self {
        let path = settings_path(dir);
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        match toml::from_str(&text) {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("settings file unreadable, using defaults: {e}");
                let _ = std::fs::rename(&path, path.with_extension("toml.broken"));
                Self::default()
            }
        }
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        let path = settings_path(dir);
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_tolerates_missing_fields() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        s.general.font_size = 16;
        s.general.organize_scheme = OrganizeScheme::Collection;
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), s);
        std::fs::write(
            settings_path(dir.path()),
            "[general]\nappearance = \"dark\"\n",
        )
        .unwrap();
        let loaded = Settings::load(dir.path());
        assert_eq!(loaded.general.appearance, Appearance::Dark);
        assert_eq!(loaded.general.font_size, DEFAULT_FONT_SIZE);
        assert_eq!(loaded.templates, Templates::default());
    }

    #[test]
    fn font_size_is_bounded_without_discarding_other_settings() {
        for (size, expected) in [(-1, MIN_FONT_SIZE), (500, MAX_FONT_SIZE)] {
            let settings: Settings = toml::from_str(&format!(
                "[general]\nfont_size = {size}\nappearance = \"dark\""
            ))
            .unwrap();
            assert_eq!(settings.general.font_size, expected);
            assert_eq!(settings.general.appearance, Appearance::Dark);
        }
    }
}
