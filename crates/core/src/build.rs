//! New parts of an Environment with Mockoon's defaults (`schema-builder.ts`).
//!
//! Derived from Mockoon, MIT license, see `THIRD_PARTY_NOTICES.md`.

use crate::migrations::NEWEST;
use crate::model::{
    BodyType, ChildType, Environment, Extra, FolderChild, Header, KeyOrder, LogicalOperator,
    Method, Route, RouteResponse, RouteType, TlsOptions, TlsType,
};
use crate::schema::new_uuid;

impl Header {
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
            extra: Extra::default(),
            key_order: KeyOrder::default(),
        }
    }
}

impl RouteResponse {
    /// An empty `200` Response with a new UUID.
    pub fn new() -> Self {
        Self {
            uuid: new_uuid(),
            body: "{}".to_owned(),
            latency: 0,
            status_code: 200,
            label: String::new(),
            headers: Vec::new(),
            body_type: BodyType::Inline,
            file_path: String::new(),
            data_bucket_id: String::new(),
            send_file_as_body: false,
            rules: Vec::new(),
            rules_operator: LogicalOperator::Or,
            disable_templating: false,
            fallback_to_404: false,
            is_default: false,
            crud_key: "id".to_owned(),
            callbacks: Vec::new(),
            extra: Extra::default(),
            key_order: KeyOrder::default(),
        }
    }
}

impl Default for RouteResponse {
    fn default() -> Self {
        Self::new()
    }
}

impl Route {
    /// An HTTP Route with a new UUID.
    pub fn http(method: Method, endpoint: String, responses: Vec<RouteResponse>) -> Self {
        Self {
            uuid: new_uuid(),
            kind: RouteType::Http,
            documentation: String::new(),
            method,
            endpoint,
            responses,
            response_mode: None,
            streaming_mode: None,
            streaming_interval: 0,
            extra: Extra::default(),
            key_order: KeyOrder::default(),
        }
    }
}

impl FolderChild {
    pub fn new(kind: ChildType, uuid: impl Into<String>) -> Self {
        Self {
            kind,
            uuid: uuid.into(),
            extra: Extra::default(),
            key_order: KeyOrder::default(),
        }
    }
}

/// The headers a new Environment answers with so that browsers may call it.
const CORS_HEADERS: [(&str, &str); 3] = [
    ("Access-Control-Allow-Origin", "*"),
    (
        "Access-Control-Allow-Methods",
        "GET,POST,PUT,PATCH,DELETE,HEAD,OPTIONS",
    ),
    (
        "Access-Control-Allow-Headers",
        "Content-Type, Origin, Accept, Authorization, Content-Length, X-Requested-With",
    ),
];

impl Environment {
    /// An Environment without Routes on port 3000, with the CORS headers.
    pub fn new(name: String) -> Self {
        Self {
            uuid: new_uuid(),
            last_migration: NEWEST,
            name,
            endpoint_prefix: String::new(),
            latency: 0,
            port: 3000,
            hostname: String::new(),
            folders: Vec::new(),
            routes: Vec::new(),
            root_children: Vec::new(),
            proxy_mode: false,
            proxy_host: String::new(),
            proxy_remove_prefix: false,
            tls_options: TlsOptions {
                enabled: false,
                kind: TlsType::Cert,
                pfx_path: String::new(),
                cert_path: String::new(),
                key_path: String::new(),
                ca_path: String::new(),
                passphrase: String::new(),
                extra: Extra::default(),
                key_order: KeyOrder::default(),
            },
            cors: true,
            headers: CORS_HEADERS
                .map(|(key, value)| Header::new(key, value))
                .to_vec(),
            proxy_req_headers: vec![Header::new("", "")],
            proxy_res_headers: vec![Header::new("", "")],
            data: Vec::new(),
            callbacks: Vec::new(),
            extra: Extra::default(),
            key_order: KeyOrder::default(),
        }
    }
}
