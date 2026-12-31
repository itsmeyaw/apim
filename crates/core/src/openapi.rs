//! Converting between `OpenAPI` (2 and 3) and Environments, as Mockoon's `openapi-converter.ts` does.
//!
//! Derived from Mockoon, MIT license, see `THIRD_PARTY_NOTICES.md`.

mod deref;
mod document;
mod files;
mod import;
mod template;

pub use deref::{Document, LoadReference};
pub use files::file_loader;
pub use import::{ImportError, import};
