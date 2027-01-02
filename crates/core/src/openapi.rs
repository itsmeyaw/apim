//! Converting between `OpenAPI` (2 and 3) and Environments, as Mockoon's `openapi-converter.ts` does.
//!
//! Derived from Mockoon, MIT license, see `THIRD_PARTY_NOTICES.md`.

mod deref;
mod document;
mod export;
mod files;
mod import;
mod left_out;
mod template;
mod yaml;

pub use deref::{Document, LoadReference, is_url};
pub use export::{Format, export};
pub use files::referenced_file;
pub use import::{ImportError, Imported, import, is_specification};
