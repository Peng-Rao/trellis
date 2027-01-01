//! Everything Trellis does that is not drawing: the library store, import
//! parsers, metadata lookup, templates and export.
#![forbid(unsafe_code)]

pub mod ai;
pub mod backup;
pub mod bibtex;
pub mod chat;
pub mod citekey;
pub mod db;
pub mod edits;
pub mod export;
pub mod files;
pub mod identifiers;
pub mod import;
pub mod journals;
pub mod library;
pub mod metadata;
pub mod model;
pub mod opencode;
pub mod pictures;
pub mod places;
pub mod ris;
pub mod settings;
pub mod store;
pub mod sync;
pub mod template;
pub mod text_clean;
pub mod undo;
pub mod zotero;
