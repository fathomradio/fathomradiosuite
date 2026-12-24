//! The map and the spot list on other screens while the window is open. Off
//! until the operator turns it on. The page itself is in `fathomlogger-screens`.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use fathomlogger_screens::{Line, Screens, Show, View, DEFAULT_PORT};

/// The running page, and the folder that remembers the accepted screens.
pub struct Wall {
    dir: PathBuf,
    running: Mutex<Option<Screens>>,
}

/// `192.168.1.20` or `192.168.1.20:7340`.
fn address(text: &str) -> Result<SocketAddr, String> {
    let text = text.trim();
    text.parse()
        .or_else(|_| {
            text.parse::<IpAddr>()
                .map(|ip| SocketAddr::new(ip, DEFAULT_PORT))
        })
        .map_err(|_| "type an address such as 192.168.1.20:7340".to_string())
}

/// This computer alone comes first, then its private addresses.
pub fn addresses() -> Vec<String> {
    std::iter::once(IpAddr::from(Ipv4Addr::LOCALHOST))
        .chain(fathomlogger_live::own_addresses())
        .map(|ip| SocketAddr::new(ip, DEFAULT_PORT).to_string())
        .collect()
}

impl Wall {
    /// `path` is the log's file.
    pub fn open(path: &std::path::Path) -> Self {
        Self {
            dir: path.with_file_name("screens"),
            running: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Option<Screens>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with<T>(&self, act: impl FnOnce(&Screens) -> T) -> Result<T, String> {
        let running = self.lock();
        running
            .as_ref()
            .map(act)
            .ok_or_else(|| "the screens are off".into())
    }

    /// Listen at `at`, in place of what ran.
    pub fn start(&self, at: &str) -> Result<(), String> {
        let at = address(at)?;
        let mut running = self.lock();
        *running = None;
        *running = Some(Screens::start(at, &self.dir)?);
        Ok(())
    }

    pub fn stop(&self) {
        *self.lock() = None;
    }

    pub fn view(&self) -> Option<View> {
        self.lock().as_ref().map(Screens::view)
    }

    pub fn show(&self, map: Option<String>, spots: Vec<Line>) -> Result<(), String> {
        self.with(|s| s.show(map, spots))?
    }

    pub fn invite(&self, open: bool) -> Result<(), String> {
        self.with(|s| s.invite(open))?
    }

    pub fn decide(&self, id: &str, accept: bool) -> Result<(), String> {
        if self.with(|s| s.decide(id, accept))? {
            Ok(())
        } else {
            Err("this screen no longer asks".into())
        }
    }

    pub fn choose(&self, id: &str, show: Show) -> Result<(), String> {
        if self.with(|s| s.choose(id, show))? {
            Ok(())
        } else {
            Err("this screen is no longer here".into())
        }
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.with(|s| s.remove(id)).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_shown_before_it_is_turned_on() {
        let dir = std::env::temp_dir().join(format!("fathom-wall-{}", std::process::id()));
        let wall = Wall::open(&dir.join("log.db"));
        assert!(wall.view().is_none() && !dir.exists());
        assert!(wall.show(None, Vec::new()).is_err() && wall.invite(true).is_err());
        assert!(wall.start("somewhere").is_err() && wall.start("8.8.8.8").is_err());
        wall.start("127.0.0.1:0").unwrap();
        wall.show(None, Vec::new()).unwrap();
        assert!(wall.view().unwrap().fingerprint.is_none());
        assert!(wall.decide("1", true).is_err());
        wall.stop();
        assert!(wall.view().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn this_computer_is_offered_first() {
        assert_eq!(addresses()[0], "127.0.0.1:7340");
        assert_eq!(address(" 192.168.1.20 ").unwrap().port(), DEFAULT_PORT);
    }
}
