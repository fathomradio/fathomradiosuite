//! The app page and its data, for a browser on this computer.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use fathom_pairing::http::{Listener, Reply, Request, Site};
use serde::Deserialize;

use crate::{Keeper, NewFeed, Push};

/// The same as in the built page: its own files, and WebAssembly.
const POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; form-action 'none'; base-uri 'none'; frame-ancestors 'none'";

/// What the page can ask for.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", deny_unknown_fields)]
enum Ask {
    Daily { on: bool },
    Switch { id: String, on: bool },
    Refresh { id: Option<String> },
    Add { feed: NewFeed },
    Remove { id: String },
    Push { to: Option<Push> },
    Say { text: String, again: bool },
}

struct Pages {
    keeper: Keeper,
    page: PathBuf,
    /// The names of this listener. Another name means that some web page
    /// pointed its own at this computer.
    hosts: OnceLock<[String; 2]>,
}

/// The running app. Drop stops it.
pub struct App {
    listener: Listener,
}

impl App {
    /// Serve the built page in `page` on loopback. Port 0 takes a free one.
    ///
    /// # Errors
    ///
    /// The page is not there, or the port is taken.
    pub fn start(keeper: Keeper, page: &Path, port: u16) -> Result<Self, String> {
        let told = |e: &dyn std::fmt::Display| format!("{}: {e}", page.display());
        let root = page.canonicalize().map_err(|e| told(&e))?;
        if !root.join("index.html").is_file() {
            return Err(told(&"there is no built page here"));
        }
        let site = Arc::new(Pages {
            keeper,
            page: root,
            hosts: OnceLock::new(),
        });
        let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let listener = Listener::start(at, None, Arc::<Pages>::clone(&site) as Arc<dyn Site>)
            .map_err(|e| format!("{at}: {e}"))?;
        let port = listener.addr().port();
        let _ = site
            .hosts
            .set([format!("127.0.0.1:{port}"), format!("localhost:{port}")]);
        Ok(Self { listener })
    }

    pub fn addr(&self) -> SocketAddr {
        self.listener.addr()
    }
}

impl Site for Pages {
    fn answer(&self, request: &Request, _: IpAddr) -> Reply {
        let ours = self.hosts.get().is_some_and(|h| h.contains(&request.host));
        let same = |origin: &String| *origin == format!("http://{}", request.host);
        if !ours || request.origin.as_ref().is_some_and(|o| !same(o)) {
            return Reply::say("403 Forbidden", "Only the app's own page may ask");
        }
        match (&*request.method, &*request.path) {
            ("GET" | "HEAD", "/data/status") => self.status(),
            ("GET" | "HEAD", path) => match path.strip_prefix("/data/file/") {
                Some(id) => self.data(id),
                None => self.file(path),
            },
            // A form of another page cannot send JSON.
            ("POST", "/data/do") if request.json && request.origin.is_some() => {
                match serde_json::from_slice(&request.body) {
                    Ok(ask) => self.act(ask),
                    Err(_) => Reply::say("400 Bad Request", "This was not understood"),
                }
            }
            _ => Reply::say("405 Method Not Allowed", "This cannot be done"),
        }
    }

    fn known(&self, _: &Request) -> bool {
        true
    }

    fn policy(&self) -> &'static str {
        POLICY
    }
}

fn missing() -> Reply {
    Reply::say("404 Not Found", "There is no such file")
}

impl Pages {
    fn status(&self) -> Reply {
        let (site, sent) = self.keeper.push();
        Reply::json(&serde_json::json!({
            "daily": self.keeper.daily(),
            "push": { "site": site, "sent": sent },
            "feeds": self.keeper.view(),
        }))
    }

    fn data(&self, id: &str) -> Reply {
        match self.keeper.text(id) {
            Ok(Some(text)) => Reply::file("text/plain; charset=utf-8", &text),
            Ok(None) => missing(),
            Err(e) => Reply::say("404 Not Found", &e),
        }
    }

    fn act(&self, ask: Ask) -> Reply {
        let keeper = &self.keeper;
        let done = match ask {
            Ask::Daily { on } => keeper.set_daily(on),
            Ask::Switch { id, on } => keeper.switch(&id, on),
            Ask::Refresh { id } => keeper.refresh(id.as_deref()).map(drop),
            Ask::Add { feed } => keeper.add(feed),
            Ask::Remove { id } => keeper.remove(&id),
            Ask::Push { to } => keeper.set_push(to),
            Ask::Say { text, again } => keeper.say(&text, again),
        };
        match done {
            Ok(()) => self.status(),
            Err(e) => Reply::say("409 Conflict", &e),
        }
    }

    fn file(&self, path: &str) -> Reply {
        let path = if path == "/" { "/index.html" } else { path };
        let plain = |part: &str| {
            !part.is_empty()
                && !part.starts_with('.')
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        };
        let mut file = self.page.clone();
        for part in path.split('/').skip(1) {
            if !plain(part) {
                return missing();
            }
            file.push(part);
        }
        let kind = match file.extension().and_then(|e| e.to_str()) {
            Some("html") => "text/html; charset=utf-8",
            Some("js") => "text/javascript; charset=utf-8",
            Some("css") => "text/css; charset=utf-8",
            Some("wasm") => "application/wasm",
            Some("svg") => "image/svg+xml",
            Some("png") => "image/png",
            Some("woff2") => "font/woff2",
            _ => return missing(),
        };
        // A link must not lead out of the folder.
        let inside = file
            .canonicalize()
            .is_ok_and(|real| real.starts_with(&self.page));
        match std::fs::read(&file) {
            Ok(body) if inside => Reply {
                status: "200 OK",
                kind,
                body,
                cookie: None,
            },
            _ => missing(),
        }
    }
}
