//! Data model, environment files and migrations. Must not depend on Rune.

mod build;
mod edit;
mod faker_v8;
mod file;
mod folders;
mod known;
mod migrations;
mod model;
pub mod openapi;
mod refs;
mod reimport;
mod save;
mod schema;

pub use edit::{Place, Removed};
pub use file::{OpenError, Opened, check};
pub use folders::{
    APP_ID, app_data_folder, file_within, read_file, read_real_file, read_real_file_anyway,
};
pub use known::{KnownFiles, MISSING, Stamp, fingerprint};
pub use migrations::NEWEST as NEWEST_MIGRATION;
pub use model::{
    BodyType, Callback, CallbackInvocation, ChildType, DataBucket, Environment, Extra, Folder,
    FolderChild, Header, KeyOrder, LogicalOperator, Method, ResponseMode, Route, RouteResponse,
    RouteType, Rule, RuleOperator, RuleTarget, StreamingMode, TlsOptions, TlsType,
};
pub use reimport::Reimport;
pub use save::{replace_file, replace_file_with};
pub use schema::{
    AS_WRITTEN, Explained, Problem, as_number, did_you_mean, json_schema, unknown_properties,
};
