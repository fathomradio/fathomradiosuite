//! One switch that keeps this app off the internet.
//!
//! Every request of [`crate::services::agent`] passes [`Gate`], so a feature
//! that forgets to look at the switch is still held back. LoTW's program and
//! the DX cluster make their own connections and look at it themselves. The
//! station, the radio and a log shared on the operator's own network are not
//! the internet and go on.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use ureq::http::{Request, Response};
use ureq::middleware::{Middleware, MiddlewareNext};
use ureq::{Body, SendBody};

/// What a feature says while the switch is on.
pub const OFFLINE: &str = "FathomLogger is offline. Go online under Settings first";

static OFF: AtomicBool = AtomicBool::new(false);

pub fn is_off() -> bool {
    OFF.load(Ordering::SeqCst)
}

/// Fails while the switch is on.
pub fn allowed() -> Result<(), String> {
    if is_off() {
        return Err(OFFLINE.into());
    }
    Ok(())
}

/// Refuses each request while the switch it was given is on.
pub struct Gate(pub &'static AtomicBool);

impl Gate {
    pub fn of_app() -> Self {
        Self(&OFF)
    }
}

impl Middleware for Gate {
    fn handle(
        &self,
        request: Request<SendBody>,
        next: MiddlewareNext,
    ) -> Result<Response<Body>, ureq::Error> {
        if self.0.load(Ordering::SeqCst) {
            return Err(ureq::Error::Other("FathomLogger is offline".into()));
        }
        next.handle(request)
    }
}

/// The switch as it was left. It lives beside the log and not in the window,
/// so that nothing is asked before the window is there.
pub struct Switch {
    file: PathBuf,
    changing: Mutex<()>,
}

impl Switch {
    /// Reads the switch and obeys it from here on.
    pub fn open(logbook: &Path) -> Self {
        let file = logbook.with_file_name("offline");
        OFF.store(
            crate::practice::folder().is_some() || kept(&file),
            Ordering::SeqCst,
        );
        Self {
            file,
            changing: Mutex::new(()),
        }
    }

    pub fn set(&self, off: bool) -> Result<(), String> {
        let _one = self.changing.lock().unwrap_or_else(|p| p.into_inner());
        if !off && crate::practice::folder().is_some() {
            return Err("A practice stays offline".into());
        }
        // Off at once, whatever the disk says. On only when that is kept.
        if off {
            OFF.store(true, Ordering::SeqCst);
        }
        keep(&self.file, off)?;
        OFF.store(off, Ordering::SeqCst);
        Ok(())
    }
}

/// A file that cannot be looked at counts as offline.
fn kept(file: &Path) -> bool {
    file.try_exists().unwrap_or(true)
}

fn keep(file: &Path, off: bool) -> Result<(), String> {
    let done = if off {
        std::fs::write(file, "FathomLogger asks nothing on the internet.\n")
    } else {
        match std::fs::remove_file(file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            done => done,
        }
    };
    done.map_err(|e| format!("the switch was not kept: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    // The app's own switch stays off here, since other tests run beside these.
    #[test]
    fn the_switch_is_kept_beside_the_log() {
        let dir = std::env::temp_dir().join(format!("fathomlogger-net-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("offline");
        assert!(!kept(&file));
        keep(&file, false).unwrap();
        keep(&file, true).unwrap();
        keep(&file, true).unwrap();
        assert!(kept(&file));
        keep(&file, false).unwrap();
        assert!(!kept(&file));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(keep(&file, true).is_err());
    }

    #[test]
    fn nothing_leaves_while_it_is_on() {
        static SWITCH: AtomicBool = AtomicBool::new(true);
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        server.set_nonblocking(true).unwrap();
        let at = format!("http://{}", server.local_addr().unwrap());
        let agent = crate::services::build_behind(false, Gate(&SWITCH));
        let why = crate::services::read_up_to(agent.get(&at).call(), 9)
            .err()
            .unwrap();
        assert_eq!(why, "was not asked: FathomLogger is offline");
        assert!(agent.post(&at).send("x").is_err());
        let nobody = server.accept().unwrap_err();
        assert_eq!(nobody.kind(), std::io::ErrorKind::WouldBlock);
        // The same agent asks again once the switch is off.
        SWITCH.store(false, Ordering::SeqCst);
        let asked = std::thread::spawn(move || {
            let _ = agent
                .get(&at)
                .config()
                .timeout_global(Some(std::time::Duration::from_secs(5)))
                .build()
                .call();
        });
        let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while server.accept().is_err() {
            assert!(std::time::Instant::now() < end, "nobody came");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        asked.join().unwrap();
    }
}
