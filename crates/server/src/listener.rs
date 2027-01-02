//! Binding the port and serving connections.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream, lookup_host};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::timeout;
use tokio_rustls::TlsAcceptor;

use crate::events::Event;
use crate::handler::handle;
use crate::server::{Live, StartError};
use crate::websocket;

/// Node's limits on the size of a request head and on the time to send it.
const MAX_HEAD: usize = 16 * 1024;
const HEAD_TIMEOUT: Duration = Duration::from_secs(60);
/// Node's limit on the time for a TLS handshake.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(120);

/// An empty hostname listens on every address, IPv4 and IPv6, as Node does.
pub(crate) async fn bind(hostname: &str, port: u16) -> Result<TcpListener, StartError> {
    let failed = |error: io::Error| match error.kind() {
        io::ErrorKind::AddrInUse => StartError::PortInUse(port),
        io::ErrorKind::PermissionDenied => StartError::PortDenied(port),
        io::ErrorKind::AddrNotAvailable => StartError::UnavailableHostname(hostname.to_owned()),
        _ => StartError::Other(error),
    };
    if hostname.is_empty() {
        let any = |address: std::net::IpAddr| listen(SocketAddr::new(address, port));
        return match any(Ipv6Addr::UNSPECIFIED.into()) {
            Err(error) if error.kind() != io::ErrorKind::AddrInUse => {
                any(Ipv4Addr::UNSPECIFIED.into())
            }
            listener => listener,
        }
        .map_err(failed);
    }
    let unknown = || StartError::UnknownHostname(hostname.to_owned());
    let Ok(mut addresses) = lookup_host((hostname, port)).await else {
        return Err(unknown());
    };
    listen(addresses.next().ok_or_else(unknown)?).map_err(failed)
}

fn listen(address: SocketAddr) -> io::Result<TcpListener> {
    let socket = Socket::new(
        Domain::for_address(address),
        Type::STREAM,
        Some(Protocol::TCP),
    )?;
    if address.ip() == Ipv6Addr::UNSPECIFIED {
        socket.set_only_v6(false)?;
    }
    // Lets a restart take the port while old connections linger. On Windows the same option
    // would let two servers share a port.
    #[cfg(unix)]
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&address.into())?;
    socket.listen(1024)?;
    TcpListener::from_std(socket.into())
}

/// Accepts connections until told to stop, then waits for them to finish.
pub(crate) async fn run(
    listener: TcpListener,
    tls: Option<TlsAcceptor>,
    live: Arc<Live>,
    mut stop: watch::Receiver<bool>,
) {
    let mut connections = JoinSet::new();
    let limit = live.options.max_connections.max(1);
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            // Past the limit a client waits in the backlog until a connection closes.
            accepted = listener.accept(), if connections.len() < limit => match accepted {
                Ok((stream, peer)) => {
                    // Only delays small answers if it fails.
                    drop(stream.set_nodelay(true));
                    let live = Arc::clone(&live);
                    let connection = open(stream, peer.ip(), tls.clone(), live, stop.clone());
                    connections.spawn(connection);
                }
                Err(error) => {
                    live.current().report(Event::Error {
                        message: format!("Cannot accept a connection: {error}"),
                        route: None,
                    });
                    // Out of file descriptors, for instance: do not spin until some are free.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
            // Frees finished connections.
            Some(_) = connections.join_next() => {}
        }
    }
    drop(listener);
    while connections.join_next().await.is_some() {}
}

/// Serves an accepted connection. A TLS handshake happens here, on the connection's own task, so that
/// a slow or failing client holds up no other.
async fn open(
    stream: TcpStream,
    peer: IpAddr,
    tls: Option<TlsAcceptor>,
    live: Arc<Live>,
    mut stop: watch::Receiver<bool>,
) {
    let Some(tls) = tls else {
        return serve(stream, peer, live, stop).await;
    };
    let handshake = tokio::select! {
        handshake = timeout(HANDSHAKE_TIMEOUT, tls.accept(stream)) => handshake,
        _ = stop.changed() => return,
    };
    // A failed handshake is the client's, such as one that does not trust the certificate.
    if let Ok(Ok(stream)) = handshake {
        serve(stream, peer, live, stop).await;
    }
}

/// Serves one connection, over any stream so that TLS can wrap it.
async fn serve<S>(stream: S, peer: IpAddr, live: Arc<Live>, mut stop: watch::Receiver<bool>)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let socket = websocket::Slot::default();
    http(stream, peer, live, &mut stop, Arc::clone(&socket)).await;
    // The connection goes on as a WebSocket, on the same task.
    if let Some(socket) = websocket::take(&socket) {
        socket.run().await;
    }
}

async fn http<S>(
    stream: S,
    peer: IpAddr,
    live: Arc<Live>,
    stop: &mut watch::Receiver<bool>,
    socket: websocket::Slot,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let service =
        service_fn(move |request| handle(Arc::clone(&live), peer, Arc::clone(&socket), request));
    let mut connection = pin!(
        http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(HEAD_TIMEOUT)
            .max_buf_size(MAX_HEAD)
            .title_case_headers(true)
            .serve_connection(TokioIo::new(stream), service)
            .with_upgrades()
    );
    // An error here is the client's: it closed early or sent something that is not HTTP.
    tokio::select! {
        result = connection.as_mut() => drop(result),
        _ = stop.changed() => {
            connection.as_mut().graceful_shutdown();
            drop(connection.await);
        }
    }
}
