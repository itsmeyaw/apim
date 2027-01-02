//! The HTTPS client for everything that sends requests.

use std::error::Error;
use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt as _, Empty, Limited};
use hyper::body::{Body, Bytes};
use hyper::header::{AUTHORIZATION, LOCATION};
use hyper::{Request, StatusCode, Uri};
use hyper_rustls::{HttpsConnector, HttpsConnectorBuilder};
use hyper_util::client::legacy::Client;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::{TokioExecutor, TokioTimer};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use tokio::time::timeout;

use crate::response::BoxError;

pub type HttpClient<B> = Client<HttpsConnector<HttpConnector>, B>;

/// An HTTP/1.1 client for `http` and `https`, trusting the system's certificates.
#[expect(
    deprecated,
    reason = "ring keeps the binary small; its lack of post-quantum keys is accepted"
)]
pub fn http_client<B>() -> io::Result<HttpClient<B>>
where
    B: Body + Send,
    B::Data: Send,
{
    let connector = HttpsConnectorBuilder::new()
        .with_provider_and_native_roots(rustls::crypto::ring::default_provider())?
        .https_or_http()
        .enable_http1()
        .build();
    Ok(Client::builder(TokioExecutor::new()).build(connector))
}

/// Common servers close an idle connection after 5 seconds or more. Giving one up sooner avoids
/// sending a request on a connection that is closing.
const PROXY_IDLE: Duration = Duration::from_secs(4);

/// The client for Proxy Mode, which checks certificates only when asked to, and for Callbacks,
/// which always check them.
#[expect(
    deprecated,
    reason = "ring keeps the binary small; its lack of post-quantum keys is accepted"
)]
pub(crate) fn proxy_client<B>(verify_tls: bool) -> io::Result<HttpClient<B>>
where
    B: Body + Send,
    B::Data: Send,
{
    let mut tcp = HttpConnector::new();
    tcp.enforce_http(false);
    // Small parts of a streamed body are sent at once.
    tcp.set_nodelay(true);
    let provider = rustls::crypto::ring::default_provider();
    let tls = HttpsConnectorBuilder::new();
    let tls = if verify_tls {
        tls.with_provider_and_native_roots(provider)?
    } else {
        tls.with_tls_config(unverified(provider)?)
    };
    let connector = tls.https_or_http().enable_http1().wrap_connector(tcp);
    Ok(Client::builder(TokioExecutor::new())
        .pool_timer(TokioTimer::new())
        .pool_idle_timeout(PROXY_IDLE)
        .build(connector))
}

fn unverified(provider: CryptoProvider) -> io::Result<ClientConfig> {
    let schemes = provider
        .signature_verification_algorithms
        .supported_schemes();
    let config = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(AnyCertificate(schemes)))
        .with_no_client_auth();
    Ok(config)
}

/// Accepts every certificate, as Mockoon's proxy does unless told to verify. Signatures are not
/// checked either: without a trusted certificate they prove nothing.
#[derive(Debug)]
struct AnyCertificate(Vec<SignatureScheme>);

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _certificate: &CertificateDer<'_>,
        _signature: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.clone()
    }
}

const MAX_SIZE: usize = 100 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(60);
/// As in Node's `fetch`.
const MAX_REDIRECTS: usize = 20;

/// Why [`fetch_text`] failed, in Mockoon's words where it has them.
#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("A token requires an HTTPS data URL or a loopback HTTP URL.")]
    InsecureToken,
    #[error("Authenticated data requests do not follow redirects. Use the final data URL.")]
    RedirectedToken,
    #[error("Authentication failed (401).")]
    Unauthorized,
    #[error("Access denied (403). Check that the token grants access to this URL.")]
    Forbidden,
    #[error("Data not found (404). Check the URL and your access to it.")]
    NotFound,
    #[error("Data request returned HTTP {0}.")]
    Status(u16),
    #[error("Cannot fetch the URL: {}", causes(.0.as_ref()))]
    Failed(BoxError),
}

/// An error and what caused it: the client's own errors only name the step that failed.
pub(crate) fn causes(error: &(dyn Error + 'static)) -> String {
    let chain = std::iter::successors(Some(error), |error| (*error).source());
    chain
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(": ")
}

/// Downloads a text file, sending `token` as a bearer token. A token is only sent encrypted or to
/// this machine, and never on to a redirect.
pub async fn fetch_text(url: &str, token: Option<&str>) -> Result<String, FetchError> {
    fetch_within(url, token, MAX_SIZE, TIMEOUT).await
}

/// [`fetch_text`] of at most `max_size` bytes in at most `time`, neither above what it allows.
pub(crate) async fn fetch_within(
    url: &str,
    token: Option<&str>,
    max_size: usize,
    time: Duration,
) -> Result<String, FetchError> {
    let fetched = fetch(url, token, max_size.min(MAX_SIZE));
    timeout(time.min(TIMEOUT), fetched)
        .await
        .map_err(|elapsed| FetchError::Failed(elapsed.into()))?
}

async fn fetch(url: &str, token: Option<&str>, max_size: usize) -> Result<String, FetchError> {
    let failed = |error: BoxError| FetchError::Failed(error);
    let mut uri: Uri = url.parse().map_err(|error| failed(Box::new(error)))?;
    if token.is_some() && uri.scheme_str() != Some("https") && !is_loopback(&uri) {
        return Err(FetchError::InsecureToken);
    }
    let client = http_client::<Empty<Bytes>>().map_err(|error| failed(error.into()))?;
    for _ in 0..=MAX_REDIRECTS {
        let mut request = Request::get(uri.clone());
        if let Some(token) = token {
            request = request.header(AUTHORIZATION, format!("Bearer {token}"));
        }
        let request = request
            .body(Empty::new())
            .map_err(|error| failed(error.into()))?;
        let response = client
            .request(request)
            .await
            .map_err(|error| failed(error.into()))?;
        match response.status() {
            status if status.is_success() => {
                let body = Limited::new(response.into_body(), max_size)
                    .collect()
                    .await
                    .map_err(failed)?;
                return String::from_utf8(body.to_bytes().to_vec())
                    .map_err(|error| failed(error.into()));
            }
            StatusCode::UNAUTHORIZED => return Err(FetchError::Unauthorized),
            StatusCode::FORBIDDEN => return Err(FetchError::Forbidden),
            StatusCode::NOT_FOUND => return Err(FetchError::NotFound),
            status if status.is_redirection() => {
                if token.is_some() {
                    return Err(FetchError::RedirectedToken);
                }
                let location = response.headers().get(LOCATION);
                let next = location
                    .and_then(|value| value.to_str().ok())
                    .and_then(|location| resolve(&uri, location));
                uri = next.ok_or(FetchError::Status(status.as_u16()))?;
            }
            status => return Err(FetchError::Status(status.as_u16())),
        }
    }
    Err(failed("too many redirects".into()))
}

fn is_loopback(uri: &Uri) -> bool {
    uri.host().is_some_and(|host| {
        host == "localhost"
            || host == "[::1]"
            || host.parse::<Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
    })
}

/// The URL that `reference`, as in a `Location` header or a `$ref`, names when found at `base`.
pub fn resolve_url(base: &str, reference: &str) -> Option<String> {
    resolve(&base.parse().ok()?, reference).map(|url| url.to_string())
}

fn resolve(base: &Uri, reference: &str) -> Option<Uri> {
    let (scheme, authority) = (base.scheme_str()?, base.authority()?);
    let absolute = if reference.contains("://") {
        reference.to_owned()
    } else if reference.starts_with("//") {
        format!("{scheme}:{reference}")
    } else if reference.starts_with('/') {
        format!("{scheme}://{authority}{reference}")
    } else {
        let folder = base
            .path()
            .rsplit_once('/')
            .map_or("", |(folder, _)| folder);
        let mut segments: Vec<&str> = folder.split('/').filter(|s| !s.is_empty()).collect();
        for segment in reference.split('/') {
            match segment {
                "." => {}
                ".." => _ = segments.pop(),
                segment => segments.push(segment),
            }
        }
        format!("{scheme}://{authority}/{}", segments.join("/"))
    };
    absolute.parse().ok()
}
