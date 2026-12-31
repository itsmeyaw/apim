//! Serving over TLS. Keys and certificates are made while the tests run.

use std::fs;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::{SinkExt as _, StreamExt as _};
use mockaw_server::{Event, MockServer, Options};
use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DistinguishedName, DnType, IsCa, KeyPair,
};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, SignatureScheme};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_tungstenite::client_async;
use tokio_tungstenite::tungstenite::Message;

use crate::support::{Reply, Server, environment, exchange, route, start_with};

const REQUEST: &str = "GET /x HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";

/// An empty folder of its own for each test.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("tls-{name}"));
    drop(fs::remove_dir_all(&folder));
    fs::create_dir_all(&folder).expect("folder");
    folder
}

/// `tlsOptions` with TLS enabled; `changes` replaces properties.
fn tls(changes: Value) -> Value {
    let mut options = json!({ "enabled": true, "type": "CERT", "pfxPath": "", "certPath": "",
                              "keyPath": "", "caPath": "", "passphrase": "" });
    if let (Some(target), Value::Object(changes)) = (options.as_object_mut(), changes) {
        target.extend(changes);
    }
    json!({ "tlsOptions": options })
}

/// Serves `GET /x` as the Environment File in `folder`, keeping the self-signed certificate in
/// `folder/kept`.
fn options(folder: &Path) -> Options {
    Options {
        folder: folder.to_owned(),
        certificate_folder: Some(folder.join("kept")),
        ..Options::default()
    }
}

async fn start(folder: &Path, changes: Value) -> Server {
    let environment = environment(&[route("get", "x", "secure")], tls(changes));
    start_with(environment, options(folder)).await
}

fn provider() -> Arc<CryptoProvider> {
    #[expect(deprecated, reason = "as the server")]
    let provider = rustls::crypto::ring::default_provider();
    Arc::new(provider)
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn trusting(roots: &[CertificateDer<'static>]) -> ClientConfig {
    let mut store = RootCertStore::empty();
    for root in roots {
        store.add(root.clone()).expect("root");
    }
    ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_root_certificates(store)
        .with_no_client_auth()
}

/// Accepts any certificate, to look at what a server presents when `webpki` would not take it.
#[derive(Debug)]
struct AnyCertificate;

impl ServerCertVerifier for AnyCertificate {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

struct Secure {
    reply: Reply,
    chain: Vec<CertificateDer<'static>>,
    protocol: Option<Vec<u8>>,
}

/// `GET /x` over TLS, asking for `name`.
async fn https(address: SocketAddr, mut config: ClientConfig, name: &str) -> io::Result<Secure> {
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let name = ServerName::try_from(name.to_owned()).map_err(io::Error::other)?;
    let stream = TcpStream::connect(address).await?;
    let stream = TlsConnector::from(Arc::new(config))
        .connect(name, stream)
        .await?;
    let connection = stream.get_ref().1;
    let chain = connection.peer_certificates().unwrap_or_default().to_vec();
    let protocol = connection.alpn_protocol().map(<[u8]>::to_vec);
    Ok(Secure {
        reply: exchange(stream, REQUEST).await,
        chain,
        protocol,
    })
}

/// Asserts that a client trusting `roots` gets the Route, and returns the chain presented.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn served(
    server: &Server,
    roots: &[CertificateDer<'static>],
) -> Vec<CertificateDer<'static>> {
    let secure = https(server.address(), trusting(roots), "localhost")
        .await
        .expect("handshake");
    assert_eq!(secure.reply.text(), "secure");
    secure.chain
}

/// The certificate a server presents, whatever it is.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
async fn presented(server: &Server) -> CertificateDer<'static> {
    let mut config = trusting(&[]);
    config
        .dangerous()
        .set_certificate_verifier(Arc::new(AnyCertificate));
    let secure = https(server.address(), config, "localhost")
        .await
        .expect("handshake");
    assert_eq!(secure.reply.text(), "secure");
    secure.chain.into_iter().next().expect("a certificate")
}

/// A root, an intermediate and a certificate for localhost, in `ca.pem` (intermediate and root),
/// `cert.pem` and `key.pem`.
struct Pki {
    root: CertificateDer<'static>,
    intermediate: CertificateDer<'static>,
    leaf: CertificateDer<'static>,
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn pki(folder: &Path) -> Pki {
    let authority = |name: &str| {
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.distinguished_name = DistinguishedName::new();
        params.distinguished_name.push(DnType::CommonName, name);
        (params, KeyPair::generate().expect("key"))
    };
    let (params, key) = authority("test root");
    let root = CertifiedIssuer::self_signed(params, key).expect("root");
    let (params, key) = authority("test intermediate");
    let intermediate = CertifiedIssuer::signed_by(params, key, &root).expect("intermediate");
    let key = KeyPair::generate().expect("key");
    let leaf = CertificateParams::new(vec!["localhost".to_owned()])
        .expect("names")
        .signed_by(&key, &intermediate)
        .expect("leaf");
    let ca = intermediate.pem() + &root.pem();
    fs::write(folder.join("ca.pem"), ca).expect("write");
    fs::write(folder.join("cert.pem"), leaf.pem()).expect("write");
    fs::write(folder.join("key.pem"), key.serialize_pem()).expect("write");
    Pki {
        root: root.der().clone(),
        intermediate: intermediate.der().clone(),
        leaf: leaf.der().clone(),
    }
}

/// Runs `openssl` in `folder`; the arguments are separated by spaces.
#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn openssl(folder: &Path, arguments: &str) -> bool {
    Command::new("openssl")
        .args(arguments.split(' '))
        .current_dir(folder)
        .output()
        .expect("openssl is installed")
        .status
        .success()
}

#[expect(clippy::expect_used, reason = "a test helper fails the test")]
fn der(pem: &Path) -> CertificateDer<'static> {
    let text = fs::read(pem).expect("certificate");
    let block = pem::parse(text).expect("PEM");
    CertificateDer::from(block.into_contents())
}

fn generated(folder: &Path) -> CertificateDer<'static> {
    der(&folder.join("kept/certificate.pem"))
}

#[tokio::test]
async fn without_a_certificate_one_is_made_for_this_machine() {
    let folder = folder("generated");
    let server = start(&folder, json!({})).await;
    let certificate = generated(&folder);

    for name in ["localhost", "127.0.0.1", "::1"] {
        let secure = https(
            server.address(),
            trusting(std::slice::from_ref(&certificate)),
            name,
        )
        .await
        .expect(name);
        assert_eq!(secure.reply.text(), "secure");
        assert_eq!(secure.chain, std::slice::from_ref(&certificate));
        // HTTP/2 is not offered, as in Mockoon.
        assert_eq!(secure.protocol.as_deref(), Some(&b"http/1.1"[..]));
    }
    assert!(
        server
            .events
            .lock()
            .expect("lock")
            .iter()
            .all(|event| { matches!(event, Event::Transaction(_)) })
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path: &str| {
            let metadata = fs::metadata(folder.join(path)).expect(path);
            metadata.permissions().mode() & 0o777
        };
        assert_eq!(mode("kept"), 0o700);
        assert_eq!(mode("kept/identity.pem"), 0o600);
    }
    // The file to trust holds no key.
    let public = fs::read_to_string(folder.join("kept/certificate.pem")).expect("certificate");
    assert!(!public.contains("PRIVATE KEY"), "{public}");
}

#[tokio::test]
async fn the_certificate_is_kept_and_differs_between_installations() {
    let one = folder("kept-one");
    let first = presented(&start(&one, json!({})).await).await;
    let again = presented(&start(&one, json!({})).await).await;
    let other = presented(&start(&folder("kept-two"), json!({})).await).await;

    assert_eq!(first, again);
    assert_ne!(first, other);
}

#[tokio::test]
async fn several_first_starts_share_one_certificate() {
    let folder = folder("together");
    let (one, two, three) = tokio::join!(
        start(&folder, json!({})),
        start(&folder, json!({})),
        start(&folder, json!({})),
    );

    for server in [one, two, three] {
        served(&server, &[generated(&folder)]).await;
    }
}

#[tokio::test]
async fn a_damaged_or_old_certificate_is_replaced() {
    let folder = folder("replaced");
    let kept = folder.join("kept");
    fs::create_dir_all(&kept).expect("folder");
    // Expired, as a kept certificate is after its lifetime.
    let key = KeyPair::generate().expect("key");
    let mut params = CertificateParams::new(vec!["localhost".to_owned()]).expect("names");
    params.not_after = rcgen::date_time_ymd(2020, 1, 1);
    let expired = params.self_signed(&key).expect("certificate");
    let expired = key.serialize_pem() + &expired.pem();

    for content in ["not a certificate".to_owned(), expired] {
        fs::write(kept.join("identity.pem"), &content).expect("write");

        let server = start(&folder, json!({})).await;

        served(&server, &[generated(&folder)]).await;
        let replaced = fs::read_to_string(kept.join("identity.pem")).expect("identity");
        assert_ne!(replaced, content);
    }
}

#[tokio::test]
async fn a_folder_that_cannot_be_written_still_serves() {
    let folder = folder("unwritable");
    // A file where the folder should be.
    fs::write(folder.join("kept"), "").expect("write");

    let server = start(&folder, json!({})).await;

    presented(&server).await;
    let events = server.events.lock().expect("lock").clone();
    assert!(
        matches!(&events[0], Event::Error { message, .. }
            if message.starts_with("Cannot keep the self-signed certificate") && message.contains("kept")),
        "{events:?}"
    );
}

#[tokio::test]
async fn a_pem_certificate_and_key_beside_the_environment_file_are_used() {
    let folder = folder("pem");
    let pki = pki(&folder);
    let files = json!({ "certPath": "cert.pem", "keyPath": "./key.pem",
                        "passphrase": "not needed" });

    let server = start(&folder, files).await;

    let chain = served(&server, std::slice::from_ref(&pki.intermediate)).await;
    assert_eq!(chain, [pki.leaf]);
    assert!(!folder.join("kept").exists(), "no certificate is made");
}

#[tokio::test]
async fn a_ca_file_completes_the_chain() {
    let folder = folder("chain");
    let pki = pki(&folder);
    let files = json!({ "certPath": folder.join("cert.pem"), "keyPath": "key.pem",
                        "caPath": "ca.pem" });

    let server = start(&folder, files).await;

    // Only the root is trusted, and no client certificate is asked for.
    let chain = served(&server, std::slice::from_ref(&pki.root)).await;
    assert_eq!(chain, [pki.leaf, pki.intermediate, pki.root]);
}

#[tokio::test]
async fn encrypted_keys_are_opened_with_the_passphrase() {
    let folder = folder("encrypted");
    let pki = pki(&folder);
    for (file, command) in [
        ("pkcs8.pem", "pkcs8 -topk8 -in key.pem -v2 aes-256-cbc"),
        ("pkcs8-des3.pem", "pkcs8 -topk8 -in key.pem -v2 des3"),
        // With `Proc-Type` and `DEK-Info` headers, as in Mockoon's test data.
        ("aes128.pem", "ec -in key.pem -aes128"),
        ("aes256.pem", "ec -in key.pem -aes256"),
        ("des3.pem", "ec -in key.pem -des3"),
    ] {
        assert!(
            openssl(
                &folder,
                &format!("{command} -out {file} -passout pass:open")
            ),
            "{command}"
        );
        let files = json!({ "certPath": "cert.pem", "keyPath": file, "passphrase": "open" });

        let server = start(&folder, files).await;

        let chain = served(&server, std::slice::from_ref(&pki.intermediate)).await;
        assert_eq!(chain, std::slice::from_ref(&pki.leaf), "{file}");
    }
}

#[tokio::test]
async fn templates_in_the_paths_and_passphrase_are_rendered() {
    let folder = folder("templated");
    let pki = pki(&folder);
    let command = "pkcs8 -topk8 -in key.pem -v2 aes-256-cbc -out locked.pem -passout pass:open";
    assert!(openssl(&folder, command), "{command}");
    let files = json!({
        "certPath": "{{lowercase 'CERT'}}.pem",
        "keyPath": "{{lowercase 'LOCKED.PEM'}}",
        "caPath": "{{lowercase 'CA'}}.pem",
        "passphrase": "{{lowercase 'OPEN'}}",
    });

    let server = start(&folder, files).await;

    let chain = served(&server, std::slice::from_ref(&pki.root)).await;
    assert_eq!(chain, [pki.leaf, pki.intermediate, pki.root]);
}

#[tokio::test]
async fn a_hand_made_rsa_certificate_is_used_as_it_is() {
    let folder = folder("rsa");
    for command in [
        "genrsa -out key.pem 2048",
        "req -new -key key.pem -subj /CN=localhost -out request.pem",
        // No extensions, so OpenSSL 3.0 writes an X.509 version 1 certificate.
        "x509 -req -in request.pem -signkey key.pem -days 30 -out cert.pem",
    ] {
        assert!(openssl(&folder, command), "{command}");
    }

    let server = start(
        &folder,
        json!({ "certPath": "cert.pem", "keyPath": "key.pem" }),
    )
    .await;

    assert_eq!(presented(&server).await, der(&folder.join("cert.pem")));
}

const EXPORT: &str = "pkcs12 -export -inkey key.pem -in cert.pem -certfile ca.pem";

#[tokio::test]
async fn pfx_files_are_used() {
    let folder = folder("pfx");
    let pki = pki(&folder);
    // LibreSSL has no `-legacy`, and writes the old algorithms without it.
    let rc2 = "-certpbe PBE-SHA1-RC2-40 -keypbe PBE-SHA1-3DES -macalg sha1";
    for (file, extra, passphrase) in [
        ("default.pfx", "", "open"),
        (
            "modern.pfx",
            "-certpbe AES-256-CBC -keypbe AES-256-CBC -macalg sha256",
            "open",
        ),
        (
            "des3.pfx",
            "-certpbe PBE-SHA1-3DES -keypbe PBE-SHA1-3DES -macalg sha1",
            "open",
        ),
        ("rc2.pfx", rc2, "open"),
        ("empty.pfx", "", ""),
    ] {
        let command = format!("{EXPORT} -out {file} -passout pass:{passphrase} {extra}");
        let command = command.trim_end();
        let written = (file == "rc2.pfx" && openssl(&folder, &format!("{command} -legacy")))
            || openssl(&folder, command);
        if cfg!(windows) && file == "rc2.pfx" && !written {
            // The OpenSSL on GitHub's Windows machines comes without its legacy algorithms.
            continue;
        }
        assert!(written, "{command}");
        let files = json!({ "type": "PFX", "pfxPath": file, "passphrase": passphrase,
                            // Ignored for PFX.
                            "certPath": "gone.pem", "keyPath": "gone.pem" });

        let server = start(&folder, files).await;

        let chain = served(&server, std::slice::from_ref(&pki.root)).await;
        assert_eq!(
            chain[..2],
            [pki.leaf.clone(), pki.intermediate.clone()],
            "{file}"
        );
    }
}

#[tokio::test]
async fn an_incomplete_selection_falls_back_to_the_generated_certificate() {
    let folder = folder("fallback");
    for options in [
        // Mockoon's app test: values left over from the other type are ignored.
        json!({ "type": "CERT", "pfxPath": "stale.pfx", "passphrase": "stale" }),
        json!({ "type": "CERT", "certPath": "gone.pem", "caPath": "gone.pem" }),
        json!({ "type": "PFX", "certPath": "gone.pem", "keyPath": "gone.pem" }),
    ] {
        let server = start(&folder, options).await;

        served(&server, &[generated(&folder)]).await;
    }
}

/// `tlsOptions`, the file that must be named, and a part of the reason.
fn bad_files() -> Vec<(Value, &'static str, &'static str)> {
    let pem = |cert: &str, key: &str| json!({ "certPath": cert, "keyPath": key });
    let pfx = |file: &str, passphrase: &str| json!({ "type": "PFX", "pfxPath": file, "passphrase": passphrase });
    let with = |mut options: Value, name: &str, value: &str| {
        options[name] = json!(value);
        options
    };
    vec![
        (pem("gone.pem", "key.pem"), "gone.pem", "file not found"),
        (pem("cert.pem", "gone.pem"), "gone.pem", "file not found"),
        (pem("junk", "key.pem"), "junk", "no certificate"),
        (pem("key.pem", "key.pem"), "key.pem", "no certificate"),
        (pem("cert.pem", "junk"), "junk", "no private key"),
        (pem("cert.pem", "cert.pem"), "cert.pem", "no private key"),
        (
            pem("cert.pem", "other.pem"),
            "other.pem",
            "does not belong to",
        ),
        (pem("cert.pem", "locked.pem"), "locked.pem", "passphrase"),
        (
            with(pem("cert.pem", "locked.pem"), "passphrase", "wrong"),
            "locked.pem",
            "passphrase",
        ),
        (
            with(pem("cert.pem", "locked8.pem"), "passphrase", "wrong"),
            "locked8.pem",
            "passphrase",
        ),
        (
            with(pem("cert.pem", "key.pem"), "caPath", "junk"),
            "junk",
            "no certificate",
        ),
        (
            with(pem("cert.pem", "key.pem"), "caPath", "gone.pem"),
            "gone.pem",
            "file not found",
        ),
        (pfx("gone.pfx", ""), "gone.pfx", "file not found"),
        (pfx("junk", ""), "junk", "not a PFX file"),
        (pfx("ok.pfx", "wrong"), "ok.pfx", "passphrase"),
    ]
}

#[tokio::test]
async fn a_bad_file_stops_the_start_and_is_named() {
    let folder = folder("bad");
    pki(&folder);
    fs::write(folder.join("junk"), "junk").expect("write");
    let other = KeyPair::generate().expect("key").serialize_pem();
    fs::write(folder.join("other.pem"), other).expect("write");
    let encrypt = "ec -in key.pem -aes256 -passout pass:open -out locked.pem";
    assert!(openssl(&folder, encrypt));
    let encrypt = "pkcs8 -topk8 -in key.pem -passout pass:open -out locked8.pem";
    assert!(openssl(&folder, encrypt));
    assert!(openssl(
        &folder,
        &format!("{EXPORT} -out ok.pfx -passout pass:open")
    ));

    for (options, file, reason) in bad_files() {
        let environment = environment(&[], tls(options.clone()));
        let started = MockServer::start(environment, self::options(&folder), |_| {}).await;

        let error = started.err().map(|error| error.to_string());
        let error = error.unwrap_or_else(|| panic!("started with {options}"));
        let path = folder.join(file);
        assert!(
            error.contains(&path.display().to_string()) && error.contains(reason),
            "{options}: {error}"
        );
    }
}

#[tokio::test]
async fn tls_can_be_disabled() {
    let folder = folder("disabled");
    let environment = environment(
        &[route("get", "x", "plain")],
        tls(json!({ "certPath": "gone.pem", "keyPath": "gone.pem" })),
    );
    let options = Options {
        disable_tls: true,
        ..options(&folder)
    };

    let server = start_with(environment, options).await;

    assert_eq!(server.get("/x").await.text(), "plain");
}

#[tokio::test]
async fn with_tls_disabled_cookies_from_the_proxy_host_lose_secure() {
    let folder = folder("disabled-proxy");
    let mut cookie = route("get", "x", "");
    cookie["responses"][0]["headers"] = json!([{ "key": "Set-Cookie", "value": "a=1; Secure" }]);
    let target = start_with(environment(&[cookie], json!({})), Options::default()).await;
    let mut changes = tls(json!({}));
    changes["proxyMode"] = json!(true);
    changes["proxyHost"] = json!(format!("http://{}", target.address()));
    let options = Options {
        disable_tls: true,
        ..options(&folder)
    };

    let server = start_with(environment(&[], changes), options).await;

    assert_eq!(server.get("/x").await.header("set-cookie"), Some("a=1"));
}

#[tokio::test]
async fn a_failed_or_silent_client_holds_nobody_up() {
    let folder = folder("handshake");
    let server = start(&folder, json!({})).await;
    let trusted = [generated(&folder)];
    let silent = TcpStream::connect(server.address())
        .await
        .expect("connects");

    // Plain HTTP is not answered, and a client that does not trust the certificate gives up.
    let mut plain = TcpStream::connect(server.address())
        .await
        .expect("connects");
    {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        plain.write_all(REQUEST.as_bytes()).await.expect("sends");
        let mut answer = Vec::new();
        drop(plain.read_to_end(&mut answer).await);
        assert!(!answer.starts_with(b"HTTP"), "{answer:?}");
    }
    assert!(
        https(server.address(), trusting(&[]), "localhost")
            .await
            .is_err()
    );
    served(&server, &trusted).await;

    let started = Instant::now();
    server.server.stop(Duration::from_secs(30)).await;
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the silent client"
    );
    drop(silent);
}

#[tokio::test]
async fn web_socket_routes_are_served_over_tls_too() {
    let folder = folder("web-socket");
    let mut echo = route("get", "ws", "{{bodyRaw}} {{baseUrl}}");
    echo["type"] = json!("ws");
    let environment = environment(&[echo], tls(json!({})));
    let server = start_with(environment, options(&folder)).await;
    let address = server.address();
    let name = ServerName::try_from("localhost").expect("a name");
    let stream = TcpStream::connect(address).await.expect("connects");
    let connector = TlsConnector::from(Arc::new(trusting(&[generated(&folder)])));
    let stream = connector.connect(name, stream).await.expect("handshake");
    let url = format!("wss://localhost:{}/ws", address.port());
    let (mut client, _) = client_async(url, stream).await.expect("upgrades");

    client.send(Message::text("secure")).await.expect("sends");
    let reply = client.next().await.expect("open").expect("reads");
    assert_eq!(
        reply.into_text().expect("text").as_str(),
        format!("secure https://localhost:{}", address.port())
    );
}
