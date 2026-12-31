//! One templated HTTP route, so the binary carries a realistic server.
use std::convert::Infallible;
use std::error::Error;

use bytes::Bytes;
use handlebars::Handlebars;
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;

pub const ADDRESS: &str = "127.0.0.1:3917";
pub const BODY: &str = "{\n  \"path\": \"{{path}}\",\n  \"items\": [\n    { \"id\": 1, \"name\": \"Lamp\" },\n    { \"id\": 2, \"name\": \"Chair\" }\n  ]\n}";

fn answer(request: &Request<Incoming>) -> Response<Full<Bytes>> {
    let data = serde_json::json!({ "path": request.uri().path() });
    let (status, body) = match Handlebars::new().render_template(BODY, &data) {
        Ok(body) => (200, body),
        Err(error) => (500, error.to_string()),
    };
    let mut response = Response::new(Full::new(Bytes::from(body)));
    *response.status_mut() = hyper::StatusCode::from_u16(status).unwrap_or_default();
    response
}

pub fn run() -> Result<(), Box<dyn Error>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let local = tokio::task::LocalSet::new();
    local.block_on(&runtime, async {
        let listener = TcpListener::bind(ADDRESS).await?;
        loop {
            let (stream, _) = listener.accept().await?;
            tokio::task::spawn_local(async move {
                let service =
                    service_fn(|request| async move { Ok::<_, Infallible>(answer(&request)) });
                let served = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
                if let Err(error) = served {
                    eprintln!("connection failed: {error}");
                }
            });
        }
    })
}
