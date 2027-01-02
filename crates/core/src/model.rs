//! The typed form of an Environment File.
//!
//! Field order is the order Mockoon writes for a new object. An object read from a file keeps the
//! order it had there, and keeps the properties this version does not know about.
//!
//! Read and write these types through the `Serialize` and `Deserialize` traits (or
//! [`Environment::parse`]): `serde(remote = "Self")` also leaves methods of the same name on each
//! type, which skip the key order.

use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::schema::AS_WRITTEN;

/// Properties of an object that are not part of the model. They are saved again as they were.
pub type Extra = Map<String, Value>;

/// The key order an object had in its file. It is formatting, not content, so it never makes two
/// values unequal.
#[derive(Clone, Debug, Default)]
pub struct KeyOrder(Option<Arc<str>>);

impl PartialEq for KeyOrder {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for KeyOrder {}

impl KeyOrder {
    fn of(value: &Value) -> Self {
        Self(value.as_object().map(|object| {
            let keys: Vec<&str> = object.keys().map(String::as_str).collect();
            keys.join("\0").into()
        }))
    }

    fn apply(&self, value: Value) -> Value {
        match (&self.0, value) {
            (Some(order), Value::Object(object)) => {
                let mut entries: Vec<(String, Value)> = object.into_iter().collect();
                // Stable: keys that were not in the file stay in model order, after the others.
                entries.sort_by_cached_key(|(key, _)| {
                    let position = order.split('\0').position(|known| known == key);
                    position.unwrap_or(usize::MAX)
                });
                Value::Object(entries.into_iter().collect())
            }
            (_, value) => value,
        }
    }
}

/// Wraps the derived code, which `serde(remote = "Self")` turns into inherent methods, so that the
/// key order is recorded when reading and applied when writing.
macro_rules! keeps_key_order {
    ($($model:ident),+) => {$(
        impl Serialize for $model {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                let value = $model::serialize(self, serde_json::value::Serializer)
                    .map_err(serde::ser::Error::custom)?;
                self.key_order.apply(value).serialize(serializer)
            }
        }

        impl<'de> Deserialize<'de> for $model {
            fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = Value::deserialize(deserializer)?;
                let key_order = KeyOrder::of(&value);
                let mut model = $model::deserialize(value).map_err(serde::de::Error::custom)?;
                model.key_order = key_order;
                Ok(model)
            }
        }
    )+};
}

/// An enum that is a fixed set of strings in the file.
macro_rules! names {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name {
            $(#[serde(rename = $text)] $variant),+
        }

        impl $name {
            /// Every value as written in the file.
            pub const NAMES: &'static [&'static str] = &[$($text),+];

            /// The value as written in the file.
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),+
                }
            }
        }
    };
}

names!(
    /// Method of a Route or Callback.
    Method {
        // `Unset` (CRUD and WebSocket Routes) and `All` stay first: Callbacks allow neither.
        Unset = "",
        All = "all",
        Get = "get",
        Post = "post",
        Put = "put",
        Patch = "patch",
        Delete = "delete",
        Head = "head",
        Options = "options",
        Propfind = "propfind",
        Proppatch = "proppatch",
        Move = "move",
        Copy = "copy",
        Mkcol = "mkcol",
        Lock = "lock",
        Unlock = "unlock",
    }
);
names!(RouteType {
    Http = "http",
    Crud = "crud",
    Ws = "ws",
});
names!(ResponseMode {
    Random = "RANDOM",
    Sequential = "SEQUENTIAL",
    DisableRules = "DISABLE_RULES",
    Fallback = "FALLBACK",
});
names!(StreamingMode {
    Unicast = "UNICAST",
    Broadcast = "BROADCAST",
});
names!(BodyType {
    Inline = "INLINE",
    DataBucket = "DATABUCKET",
    File = "FILE",
});
names!(LogicalOperator {
    Or = "OR",
    And = "AND",
});
names!(
    /// What a Rule looks at.
    RuleTarget {
        Body = "body",
        Query = "query",
        Header = "header",
        Cookie = "cookie",
        Params = "params",
        Path = "path",
        Method = "method",
        RequestNumber = "request_number",
        GlobalVar = "global_var",
        DataBucket = "data_bucket",
        Templating = "templating",
    }
);
names!(RuleOperator {
    Equals = "equals",
    Regex = "regex",
    RegexCaseInsensitive = "regex_i",
    Null = "null",
    EmptyArray = "empty_array",
    ArrayIncludes = "array_includes",
    ValidJsonSchema = "valid_json_schema",
});
names!(TlsType {
    Cert = "CERT",
    Pfx = "PFX",
});
names!(ChildType {
    Route = "route",
    Folder = "folder",
});

/// One mock API: the content of one Environment File.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", rename_all = "camelCase")]
pub struct Environment {
    pub uuid: String,
    pub last_migration: u32,
    pub name: String,
    pub endpoint_prefix: String,
    /// Milliseconds.
    pub latency: u64,
    pub port: u16,
    pub hostname: String,
    pub folders: Vec<Folder>,
    pub routes: Vec<Route>,
    pub root_children: Vec<FolderChild>,
    pub proxy_mode: bool,
    pub proxy_host: String,
    pub proxy_remove_prefix: bool,
    pub tls_options: TlsOptions,
    pub cors: bool,
    pub headers: Vec<Header>,
    pub proxy_req_headers: Vec<Header>,
    pub proxy_res_headers: Vec<Header>,
    pub data: Vec<DataBucket>,
    pub callbacks: Vec<Callback>,
    #[serde(flatten)]
    pub extra: Extra,
    #[serde(skip)]
    pub key_order: KeyOrder,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", rename_all = "camelCase")]
pub struct TlsOptions {
    pub enabled: bool,
    #[serde(rename = "type")]
    pub kind: TlsType,
    pub pfx_path: String,
    pub cert_path: String,
    pub key_path: String,
    pub ca_path: String,
    pub passphrase: String,
    #[serde(flatten)]
    pub extra: Extra,
    #[serde(skip)]
    pub key_order: KeyOrder,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Header {
    pub key: String,
    pub value: String,
    #[serde(flatten)]
    pub extra: Extra,
    #[serde(skip)]
    pub key_order: KeyOrder,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Folder {
    pub uuid: String,
    pub name: String,
    pub children: Vec<FolderChild>,
    #[serde(flatten)]
    pub extra: Extra,
    #[serde(skip)]
    pub key_order: KeyOrder,
}

/// A reference to a Route or Folder, in the order they are listed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct FolderChild {
    #[serde(rename = "type")]
    pub kind: ChildType,
    pub uuid: String,
    #[serde(flatten)]
    pub extra: Extra,
    #[serde(skip)]
    pub key_order: KeyOrder,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", rename_all = "camelCase")]
pub struct Route {
    pub uuid: String,
    #[serde(rename = "type")]
    pub kind: RouteType,
    pub documentation: String,
    pub method: Method,
    pub endpoint: String,
    pub responses: Vec<RouteResponse>,
    pub response_mode: Option<ResponseMode>,
    pub streaming_mode: Option<StreamingMode>,
    /// Milliseconds.
    pub streaming_interval: u64,
    #[serde(flatten)]
    pub extra: Extra,
    #[serde(skip)]
    pub key_order: KeyOrder,
}

/// A Response of a Route.
#[expect(
    clippy::struct_excessive_bools,
    reason = "these are independent settings of the file format"
)]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", rename_all = "camelCase")]
pub struct RouteResponse {
    pub uuid: String,
    pub body: String,
    /// Milliseconds.
    pub latency: u64,
    pub status_code: u16,
    pub label: String,
    pub headers: Vec<Header>,
    pub body_type: BodyType,
    pub file_path: String,
    #[serde(rename = "databucketID")]
    pub data_bucket_id: String,
    pub send_file_as_body: bool,
    pub rules: Vec<Rule>,
    pub rules_operator: LogicalOperator,
    pub disable_templating: bool,
    #[serde(rename = "fallbackTo404")]
    pub fallback_to_404: bool,
    #[serde(rename = "default")]
    pub is_default: bool,
    pub crud_key: String,
    pub callbacks: Vec<CallbackInvocation>,
    #[serde(flatten)]
    pub extra: Extra,
    #[serde(skip)]
    pub key_order: KeyOrder,
}

impl RouteResponse {
    /// Whether the headers are sent [as written](AS_WRITTEN). Templating has to be off too, so that
    /// switching it on gives the usual Response again.
    pub fn is_as_written(&self) -> bool {
        let marked = self.extra.get(AS_WRITTEN).and_then(Value::as_bool);
        self.disable_templating && marked == Some(true)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct Rule {
    pub target: RuleTarget,
    pub modifier: String,
    pub value: String,
    pub invert: bool,
    pub operator: RuleOperator,
    #[serde(flatten)]
    pub extra: Extra,
    #[serde(skip)]
    pub key_order: KeyOrder,
}

/// A Response's reference to a Callback it sends.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct CallbackInvocation {
    /// UUID of the Callback.
    pub uuid: String,
    /// Milliseconds.
    pub latency: u64,
    #[serde(flatten)]
    pub extra: Extra,
    #[serde(skip)]
    pub key_order: KeyOrder,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self")]
pub struct DataBucket {
    pub uuid: String,
    /// Short id used by Templates and Rules.
    pub id: String,
    pub name: String,
    pub documentation: String,
    pub value: String,
    #[serde(flatten)]
    pub extra: Extra,
    #[serde(skip)]
    pub key_order: KeyOrder,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(remote = "Self", rename_all = "camelCase")]
pub struct Callback {
    pub uuid: String,
    /// Short id used by Templates.
    pub id: String,
    pub uri: String,
    pub name: String,
    pub documentation: String,
    pub method: Method,
    pub headers: Vec<Header>,
    pub body_type: BodyType,
    pub body: String,
    #[serde(rename = "databucketID")]
    pub data_bucket_id: String,
    pub file_path: String,
    pub send_file_as_body: bool,
    #[serde(flatten)]
    pub extra: Extra,
    #[serde(skip)]
    pub key_order: KeyOrder,
}

keeps_key_order!(
    Environment,
    TlsOptions,
    Header,
    Folder,
    FolderChild,
    Route,
    RouteResponse,
    Rule,
    CallbackInvocation,
    DataBucket,
    Callback
);
