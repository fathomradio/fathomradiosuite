//! The page over TLS at one private address.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use fathom_core::SendSpeed;
use fathom_pairing::{address, identity, secret};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde::Deserialize;
use serde_json::json;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::task::{JoinHandle, JoinSet};
use tokio_rustls::TlsAcceptor;
use tower::ServiceExt;

use super::desk::{Caller, Who};
use super::Paired;

const LOOK: Duration = Duration::from_secs(1);
/// A peer that is slow to greet or to send its headers is dropped.
const GREET: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 128;
pub(super) const COOKIE: &str = "__Host-fathomcw";
/// A browser keeps a cookie at most 400 days.
const COOKIE_S: u64 = 400 * 24 * 60 * 60;
/// The page's own scripts and its WebAssembly, and nothing from elsewhere.
const POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; \
    style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; media-src 'self' blob:; \
    worker-src 'self' blob:; object-src 'none'; base-uri 'none'; form-action 'self'; \
    frame-ancestors 'none'";

/// The address a request came from.
#[derive(Clone, Copy)]
pub(super) struct Peer(pub(super) SocketAddr);

#[derive(Clone)]
struct Lan {
    paired: Paired,
    listen: SocketAddr,
}

/// Dropping it closes the port and every connection.
struct Open(JoinHandle<()>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Keep the port open while its address is here.
///
/// It waits for an address that is not there at the start, which is usual when
/// a computer boots. An address that goes away later may come back as another
/// network's, so then it stays closed until the operator opens it.
pub(super) async fn keep_open(paired: &Paired, app: Router) {
    let listen = paired.desk.lock().listen;
    let app = site_for(paired, app);
    let mut open: Option<Open> = None;
    let mut wanted = true;
    let mut told = String::new();
    loop {
        if paired.ask(|desk| std::mem::take(&mut desk.reopen)).await {
            wanted = true;
        }
        if open.is_some() {
            if !address::present(listen.ip()) {
                open = None;
                wanted = false;
                let why = "the address went away; `fathom devices open` opens it again";
                eprintln!("paired devices: {why}");
                paired
                    .ask(move |desk| {
                        desk.close("the listener's address went away");
                        desk.problem = Some(why.into());
                    })
                    .await;
            }
        } else if wanted {
            match bind(paired, listen, app.clone()).await {
                Ok(now) => {
                    println!("devices https://{listen}  (`fathom devices add` lets one in)");
                    open = Some(now);
                    told.clear();
                }
                Err(why) => {
                    if told != why {
                        eprintln!("paired devices: {why}; will keep trying");
                        told.clone_from(&why);
                    }
                    paired.ask(move |desk| desk.problem = Some(why)).await;
                }
            }
        }
        tokio::time::sleep(LOOK).await;
    }
}

async fn bind(paired: &Paired, listen: SocketAddr, app: Router) -> Result<Open, String> {
    let kept = paired.ask(super::desk::Desk::identity).await?;
    let (tls, certificate) = identity::tls(&kept)?;
    let listener = TcpListener::bind(listen)
        .await
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::AddrNotAvailable => {
                format!("this computer does not have {} now", listen.ip())
            }
            _ => format!("{listen}: {err}"),
        })?;
    let print = secret::fingerprint(&certificate);
    paired
        .ask(move |desk| {
            desk.fingerprint = Some(print);
            desk.problem = None;
        })
        .await;
    Ok(Open(tokio::spawn(accept(
        listener,
        TlsAcceptor::from(tls),
        app,
    ))))
}

async fn accept(listener: TcpListener, tls: TlsAcceptor, app: Router) {
    let room = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut open = JoinSet::new();
    loop {
        while open.try_join_next().is_some() {}
        let Ok((stream, peer)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        let Ok(place) = Arc::clone(&room).try_acquire_owned() else {
            continue;
        };
        let _ = stream.set_nodelay(true);
        let (tls, app) = (tls.clone(), app.clone());
        open.spawn(async move {
            let _place = place;
            let Ok(Ok(stream)) = tokio::time::timeout(GREET, tls.accept(stream)).await else {
                return;
            };
            let service = hyper::service::service_fn(move |request: hyper::Request<_>| {
                let mut request = request.map(Body::new);
                request.extensions_mut().insert(Peer(peer));
                let app = app.clone();
                async move { Ok::<_, Infallible>(app.oneshot(request).await.into_response()) }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(GREET)
                .serve_connection(TokioIo::new(stream), service)
                .with_upgrades()
                .await;
        });
    }
}

/// `app` for paired devices, with joining and sending added.
pub(super) fn site_for(paired: &Paired, app: Router) -> Router {
    let lan = Lan {
        paired: paired.clone(),
        listen: paired.desk.lock().listen,
    };
    let small = DefaultBodyLimit::max(4 * 1024);
    let join = Router::new()
        .route(
            "/join",
            get(|| file("text/html", include_str!("join.html"))),
        )
        .route(
            "/join.js",
            get(|| file("text/javascript", include_str!("join.js"))),
        )
        .route(
            "/join.css",
            get(|| file("text/css", include_str!("join.css"))),
        )
        .route("/join/state", get(join_state))
        .route("/join", post(join))
        .layer(small)
        .with_state(lan.clone());
    let send = Router::new()
        .route("/api/send/status", post(status))
        .route("/api/send/arm", post(arm))
        .route("/api/send/disarm", post(disarm))
        .route("/api/send/text", post(text))
        .route("/api/send/stop", post(stop))
        .route("/api/send/speed", post(speed))
        .layer(small)
        .with_state(lan.clone());
    app.merge(send)
        .layer(middleware::from_fn_with_state(lan.clone(), devices_only))
        .merge(join)
        .layer(middleware::from_fn_with_state(lan, own_page_only))
}

async fn file(kind: &'static str, text: &'static str) -> impl IntoResponse {
    let kind = format!("{kind}; charset=utf-8");
    ([(header::CONTENT_TYPE, kind)], text)
}

fn refuse(status: StatusCode, why: &str) -> Response {
    (status, Json(json!({"ok": false, "reason": why}))).into_response()
}

/// Why a request is not from this site's own page: another site open in the
/// same browser, or a name pointed at this address, may not use it.
fn foreign(listen: SocketAddr, request: &Request) -> Option<Response> {
    let mut host = listen.to_string();
    // A browser leaves out port 443.
    if let Some(bare) = host.strip_suffix(":443") {
        host = bare.into();
    }
    let shown = request.headers().get(header::HOST);
    if shown.is_none_or(|shown| shown.as_bytes() != host.as_bytes()) {
        return Some(refuse(StatusCode::MISDIRECTED_REQUEST, "wrong address"));
    }
    let origin = request.headers().get(header::ORIGIN);
    let ours = origin.is_some_and(|o| o.as_bytes() == format!("https://{host}").as_bytes());
    let reads = matches!(*request.method(), Method::GET | Method::HEAD);
    (!ours && (!reads || origin.is_some()))
        .then(|| refuse(StatusCode::FORBIDDEN, "another site may not do this"))
}

async fn own_page_only(State(lan): State<Lan>, request: Request, next: Next) -> Response {
    if let Some(refused) = foreign(lan.listen, &request) {
        return refused;
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in [
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    response
}

fn key(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .find_map(|pair| pair.trim().strip_prefix(COOKIE)?.strip_prefix('='))
        .map(str::to_string)
}

async fn who(lan: &Lan, peer: Peer, headers: &HeaderMap) -> Who {
    let Some(key) = key(headers) else {
        return Who::Nobody;
    };
    lan.paired
        .ask(move |desk| desk.who(&key, peer.0.ip(), Instant::now()))
        .await
}

async fn devices_only(
    State(lan): State<Lan>,
    Extension(peer): Extension<Peer>,
    mut request: Request,
    next: Next,
) -> Response {
    if let Who::Device(caller) = who(&lan, peer, request.headers()).await {
        request.extensions_mut().insert(caller);
        return next.run(request).await;
    }
    if request.uri().path() == "/" {
        return Redirect::to("/join").into_response();
    }
    refuse(StatusCode::UNAUTHORIZED, "this device has not joined")
}

async fn join_state(
    State(lan): State<Lan>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
) -> Response {
    let state = match who(&lan, peer, &headers).await {
        Who::Nobody => "out",
        Who::Waiting => "waiting",
        Who::Device(_) => "in",
    };
    Json(json!({"state": state})).into_response()
}

#[derive(Deserialize)]
struct Join {
    code: String,
    name: String,
}

async fn join(
    State(lan): State<Lan>,
    Extension(peer): Extension<Peer>,
    Json(asked): Json<Join>,
) -> Response {
    let joined = lan
        .paired
        .ask(move |desk| desk.join(&asked.code, &asked.name, peer.0.ip(), Instant::now()))
        .await;
    match joined {
        Ok(key) => {
            let cookie = format!(
                "{COOKIE}={key}; Path=/; Max-Age={COOKIE_S}; Secure; HttpOnly; SameSite=Strict"
            );
            ([(header::SET_COOKIE, cookie)], Json(json!({"ok": true}))).into_response()
        }
        Err(why) => refuse(StatusCode::FORBIDDEN, &why),
    }
}

/// A device the operator lets send.
struct Sender(Caller);

impl<S: Sync> FromRequestParts<S> for Sender {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Response> {
        parts
            .extensions
            .get::<Caller>()
            .filter(|caller| caller.may_send)
            .cloned()
            .map(Self)
            .ok_or_else(|| {
                refuse(
                    StatusCode::FORBIDDEN,
                    "The operator has not let this device send",
                )
            })
    }
}

#[derive(Deserialize)]
struct Beat {
    session: Option<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Speed {
    char_wpm: f32,
    overall_wpm: f32,
}

impl From<Speed> for SendSpeed {
    fn from(speed: Speed) -> Self {
        Self::farnsworth(speed.char_wpm, speed.overall_wpm)
    }
}

/// What the armed page asks for.
#[derive(Deserialize)]
struct Order<T> {
    session: String,
    #[serde(flatten)]
    what: T,
}

#[derive(Deserialize)]
struct Text {
    number: u64,
    text: String,
    #[serde(default)]
    label: String,
}

#[derive(Deserialize)]
struct Number {
    number: u64,
}

fn done(result: Result<(), String>) -> Response {
    match result {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(why) => refuse(StatusCode::CONFLICT, &why),
    }
}

async fn status(
    State(lan): State<Lan>,
    Sender(caller): Sender,
    Json(beat): Json<Beat>,
) -> Response {
    let status = lan
        .paired
        .ask(move |desk| desk.status(&caller, beat.session.as_deref(), Instant::now()))
        .await;
    Json(status).into_response()
}

async fn arm(State(lan): State<Lan>, Sender(caller): Sender, Json(speed): Json<Speed>) -> Response {
    let armed = lan
        .paired
        .ask(move |desk| desk.arm(&caller, speed.into(), Instant::now()))
        .await;
    match armed {
        Ok(session) => Json(json!({"ok": true, "session": session})).into_response(),
        Err(why) => refuse(StatusCode::CONFLICT, &why),
    }
}

async fn disarm(
    State(lan): State<Lan>,
    Sender(caller): Sender,
    Json(beat): Json<Beat>,
) -> Response {
    lan.paired
        .ask(move |desk| {
            desk.disarm(
                &caller,
                beat.session.as_deref().unwrap_or_default(),
                Instant::now(),
            );
        })
        .await;
    done(Ok(()))
}

async fn text(
    State(lan): State<Lan>,
    Sender(caller): Sender,
    Json(Order { session, what }): Json<Order<Text>>,
) -> Response {
    done(
        lan.paired
            .ask(move |desk| {
                desk.text(
                    &caller,
                    &session,
                    what.number,
                    &what.text,
                    &what.label,
                    Instant::now(),
                )
            })
            .await,
    )
}

async fn stop(
    State(lan): State<Lan>,
    Sender(caller): Sender,
    Json(Order { session, what }): Json<Order<Number>>,
) -> Response {
    done(
        lan.paired
            .ask(move |desk| desk.stop(&caller, &session, what.number, Instant::now()))
            .await,
    )
}

async fn speed(
    State(lan): State<Lan>,
    Sender(caller): Sender,
    Json(Order { session, what }): Json<Order<Speed>>,
) -> Response {
    done(
        lan.paired
            .ask(move |desk| desk.speed(&caller, &session, what.into(), Instant::now()))
            .await,
    )
}
