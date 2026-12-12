//! Backup and restore of the whole library as one zip file.

use std::io::{Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::db::{Database, Error, Result, SCHEMA_VERSION};
use crate::library::Library;
use crate::settings::Settings;
use crate::store::Store;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    pub schema_version: i64,
    pub app_version: String,
    pub created: i64,
    pub papers: usize,
    pub collections: usize,
    pub tags: usize,
}

const FORMAT: u32 = 1;

fn zip_err(e: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("backup file error: {e}"))
}

/// Writes `library.sqlite`, `settings.toml` and `manifest.json` into a zip.
pub fn create(store: &Store, dest: &Path) -> Result<Manifest> {
    let tmp = std::env::temp_dir().join(format!("trellis-backup-{}.sqlite", uuid::Uuid::new_v4()));
    store.db().snapshot_to(&tmp)?;
    let manifest = Manifest {
        format: FORMAT,
        schema_version: SCHEMA_VERSION,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        created: chrono::Utc::now().timestamp(),
        papers: store.lib.papers.len(),
        collections: store.lib.collections.len(),
        tags: store.lib.tags.len(),
    };
    let result = (|| -> Result<()> {
        let file = std::fs::File::create(dest).map_err(zip_err)?;
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("manifest.json", opts).map_err(zip_err)?;
        zip.write_all(serde_json::to_string_pretty(&manifest)?.as_bytes())
            .map_err(zip_err)?;
        zip.start_file("settings.toml", opts).map_err(zip_err)?;
        zip.write_all(
            toml::to_string_pretty(&store.settings)
                .map_err(zip_err)?
                .as_bytes(),
        )
        .map_err(zip_err)?;
        zip.start_file("library.sqlite", opts).map_err(zip_err)?;
        let bytes = std::fs::read(&tmp).map_err(zip_err)?;
        zip.write_all(&bytes).map_err(zip_err)?;
        zip.finish().map_err(zip_err)?;
        Ok(())
    })();
    let _ = std::fs::remove_file(&tmp);
    result.map(|_| manifest)
}

/// Checks a backup and restores it over the current library. Nothing is
/// replaced unless the archive's database opens and reads cleanly.
pub fn restore(store: &mut Store, src: &Path) -> Result<Manifest> {
    let file = std::fs::File::open(src).map_err(zip_err)?;
    let mut zip = zip::ZipArchive::new(file).map_err(zip_err)?;
    let manifest: Manifest = {
        let mut f = zip.by_name("manifest.json").map_err(|_| {
            Error::Invalid("This file is not a Trellis backup (no manifest).".into())
        })?;
        let mut s = String::new();
        f.read_to_string(&mut s).map_err(zip_err)?;
        serde_json::from_str(&s)?
    };
    if manifest.format > FORMAT || manifest.schema_version > SCHEMA_VERSION {
        return Err(Error::Invalid(
            "This backup was made by a newer version of Trellis.".into(),
        ));
    }
    let tmp = std::env::temp_dir().join(format!("trellis-restore-{}.sqlite", uuid::Uuid::new_v4()));
    {
        let mut f = zip.by_name("library.sqlite").map_err(zip_err)?;
        let mut out = std::fs::File::create(&tmp).map_err(zip_err)?;
        std::io::copy(&mut f, &mut out).map_err(zip_err)?;
    }
    let settings: Option<Settings> = zip.by_name("settings.toml").ok().and_then(|mut f| {
        let mut s = String::new();
        f.read_to_string(&mut s).ok()?;
        toml::from_str(&s).ok()
    });
    let check = Database::open(&tmp).and_then(|db| {
        let ok: String = db
            .connection()
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        if ok != "ok" {
            return Err(Error::Invalid(format!("Backup database is damaged: {ok}")));
        }
        Library::load(&db)?;
        crate::sync::prepare_restore(&db)
    });
    let result = check.and_then(|_| {
        // Persist the pause before replacing the library, even for an older
        // archive without settings. Never adopt another Mac's sync folder.
        if store.settings.sync.enabled {
            let mut paused = store.settings.clone();
            paused.sync.enabled = false;
            paused.save(&store.dir).map_err(zip_err)?;
            store.settings = paused;
        }
        store.replace_database(&tmp)
    });
    let _ = std::fs::remove_file(&tmp);
    for ext in ["sqlite-wal", "sqlite-shm"] {
        let _ = std::fs::remove_file(tmp.with_extension(ext));
    }
    result?;
    if let Some(mut s) = settings {
        s.sync = store.settings.sync.clone();
        store.settings = s;
        store.save_settings().map_err(zip_err)?;
    }
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::Incoming;
    use crate::model::Paper;
    use crate::store::Duplicate;

    #[test]
    fn round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let lib_dir = dir.path().join("lib");
        let mut store = Store::open(&lib_dir).unwrap();
        store
            .add(
                Incoming {
                    paper: Paper::new("Kept Paper Title"),
                    tags: vec![],
                },
                &[],
                &[],
                Duplicate::Skip,
            )
            .unwrap();
        let zip = dir.path().join("backup.zip");
        let m = create(&store, &zip).unwrap();
        assert_eq!(m.papers, 1);
        let extra = store
            .add(
                Incoming {
                    paper: Paper::new("Added After Backup"),
                    tags: vec![],
                },
                &[],
                &[],
                Duplicate::Skip,
            )
            .unwrap();
        assert_eq!(store.lib.papers.len(), 2);
        restore(&mut store, &zip).unwrap();
        assert_eq!(store.lib.papers.len(), 1);
        assert!(store.lib.paper(extra.id()).is_none());
        std::fs::write(dir.path().join("bad.zip"), b"nope").unwrap();
        assert!(restore(&mut store, &dir.path().join("bad.zip")).is_err());
        assert_eq!(store.lib.papers.len(), 1);
    }
}
