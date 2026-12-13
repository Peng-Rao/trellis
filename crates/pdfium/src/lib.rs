//! Google's PDFium, loaded once per process. The PDF viewer and Trellis's PDF
//! reading both go through here, because PDFium can only
//! be bound once and is not thread-safe.
//!
//! The library (`libpdfium.dylib`, `libpdfium.so` or `pdfium.dll`) is looked
//! for, in order:
//!
//! 1. `$TRELLIS_PDFIUM`, a directory or the library file itself;
//! 2. directories given to [`set_search_paths`];
//! 3. next to the executable, then `../Frameworks` (a macOS app bundle) and
//!    `../lib`;
//! 4. in debug builds, `vendor/pdfium/lib` where `script/fetch-pdfium.sh`
//!    puts it;
//! 5. wherever the system's loader finds it.
#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};

pub use pdfium_render;
use pdfium_render::prelude::Pdfium;

static SEARCH_PATHS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static PDFIUM: OnceLock<Result<Pdfium, String>> = OnceLock::new();
static LOCK: Mutex<()> = Mutex::new(());

/// Extra directories to look for PDFium in. Call before the first PDF opens.
pub fn set_search_paths(dirs: Vec<PathBuf>) {
    *SEARCH_PATHS.lock().unwrap_or_else(|e| e.into_inner()) = dirs;
}

/// Holds PDFium for the caller: every call into it must happen under this.
/// Not reentrant, so take it once per operation.
pub fn lock() -> MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// The process's PDFium, loading it on first use.
pub fn pdfium() -> Result<&'static Pdfium, String> {
    PDFIUM.get_or_init(load).as_ref().map_err(Clone::clone)
}

fn candidates() -> Vec<PathBuf> {
    let file = |dir: &Path| Pdfium::pdfium_platform_library_name_at_path(dir);
    let mut out = Vec::new();
    if let Some(p) = std::env::var_os("TRELLIS_PDFIUM").map(PathBuf::from) {
        out.push(if p.is_dir() { file(&p) } else { p });
    }
    let extra = SEARCH_PATHS.lock().map(|d| d.clone()).unwrap_or_default();
    out.extend(extra.iter().map(|d| file(d)));
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from))
    {
        out.push(file(&dir));
        out.push(file(&dir.join("../Frameworks")));
        out.push(file(&dir.join("../lib")));
    }
    if cfg!(debug_assertions) {
        out.push(file(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/pdfium/lib"),
        ));
    }
    out
}

/// Runs once, inside `OnceLock::get_or_init`, which already keeps other
/// threads out. It must not take [`lock`]: callers commonly hold it already.
fn load() -> Result<Pdfium, String> {
    if let Some(path) = candidates().into_iter().find(|p| p.is_file()) {
        return Pdfium::bind_to_library(&path)
            .map(Pdfium::new)
            .map_err(|e| format!("couldn’t load {}: {e:?}", path.display()));
    }
    Pdfium::bind_to_system_library()
        .map(Pdfium::new)
        .map_err(|_| "the PDFium library was not found (run script/fetch-pdfium.sh)".to_string())
}
