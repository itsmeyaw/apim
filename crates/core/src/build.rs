//! New parts of an Environment with Mockoon's defaults (`schema-builder.ts`).
//!
//! Derived from Mockoon, MIT license, see `THIRD_PARTY_NOTICES.md`.

use crate::migrations::NEWEST;
use crate::model::{
    BodyType, Callback, CallbackInvocation, ChildType, DataBucket, Environment, Extra, Folder,
    FolderChild, Header, KeyOrder, LogicalOperator, Method, Route, RouteResponse, RouteType, Rule,
    RuleOperator, RuleTarget, TlsOptions, TlsType,
};
use crate::schema::{new_short_id, new_uuid};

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
    /// A Route of this kind with its Default Response, as the Mockoon app adds one.
    pub fn new(kind: RouteType) -> Self {
        let mut response = RouteResponse {
            is_default: true,
            ..RouteResponse::new()
        };
        let mut route = Self::http(Method::Get, String::new(), Vec::new());
        route.kind = kind;
        match kind {
            RouteType::Http => {}
            RouteType::Crud => {
                route.method = Method::Unset;
                response.body_type = BodyType::DataBucket;
            }
            RouteType::Ws => {
                route.streaming_interval = 100;
                response.send_file_as_body = true;
            }
        }
        route.responses.push(response);
        route
    }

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

impl Folder {
    /// An empty Folder with a new UUID.
    pub fn new() -> Self {
        Self {
            uuid: new_uuid(),
            name: "New folder".to_owned(),
            children: Vec::new(),
            extra: Extra::default(),
            key_order: KeyOrder::default(),
        }
    }
}

impl Default for Folder {
    fn default() -> Self {
        Self::new()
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

impl DataBucket {
    /// An empty list with a new UUID and id.
    pub fn new() -> Self {
        Self {
            uuid: new_uuid(),
            id: new_short_id(),
            name: "New data".to_owned(),
            documentation: String::new(),
            value: "[\n]".to_owned(),
            extra: Extra::default(),
            key_order: KeyOrder::default(),
        }
    }
}

impl Default for DataBucket {
    fn default() -> Self {
        Self::new()
    }
}

impl Callback {
    /// A `POST` to nowhere yet, with a new UUID and id.
    pub fn new() -> Self {
        Self {
            uuid: new_uuid(),
            id: new_short_id(),
            uri: String::new(),
            name: "Callback".to_owned(),
            documentation: String::new(),
            method: Method::Post,
            headers: Vec::new(),
            body_type: BodyType::Inline,
            body: String::new(),
            data_bucket_id: String::new(),
            file_path: String::new(),
            send_file_as_body: true,
            extra: Extra::default(),
            key_order: KeyOrder::default(),
        }
    }
}

impl Default for Callback {
    fn default() -> Self {
        Self::new()
    }
}

impl Rule {
    /// The body equals nothing yet.
    pub fn new() -> Self {
        Self {
            target: RuleTarget::Body,
            modifier: String::new(),
            value: String::new(),
            invert: false,
            operator: RuleOperator::Equals,
            extra: Extra::default(),
            key_order: KeyOrder::default(),
        }
    }
}

impl Default for Rule {
    fn default() -> Self {
        Self::new()
    }
}

impl CallbackInvocation {
    /// Sends the Callback with this UUID at once.
    pub fn new(uuid: impl Into<String>) -> Self {
        Self {
            uuid: uuid.into(),
            latency: 0,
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
    /// What the Mockoon app makes for a new Environment File: one HTTP Route and the headers.
    pub fn starter(name: String) -> Self {
        let mut environment = Self::new(name);
        let content_type = Header::new("Content-Type", "application/json");
        environment.headers.insert(0, content_type);
        environment.add_route(RouteType::Http, None);
        environment
    }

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
