//! Sharing the log over a private network while the window is open: as the
//! coordinator, or as a computer that joined one. Off until the operator
//! turns it on. The exchange itself is in `fathomlogger-live`.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use fathomlogger_core::{FieldHolding, FieldTaken};
use fathomlogger_live::{Host, HostSetup, Log, Member, Since, View, DEFAULT_PORT};
use serde::Serialize;

use crate::desk::{activation_key, share_start, Desk};

/// What the page keeps. Codes, keys and accepted computers stay out of it.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    /// Coordinate, or go on with the log that was joined.
    pub lead: bool,
    /// The activation key's file. Only the coordinator chooses one.
    pub key_file: Option<PathBuf>,
    /// The private address to listen at.
    pub address: String,
    pub label: String,
    /// UTC, as `2026-12-22T12:00`. Contacts made earlier stay private.
    pub since: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveView {
    #[serde(flatten)]
    view: View,
    /// The activation key that the coordinator sent, for the conflicts.
    key_file: Option<PathBuf>,
}

#[derive(Default)]
enum Running {
    #[default]
    Off,
    Lead(Host),
    Member(Member),
}

#[derive(Default)]
pub struct Live(Mutex<Running>);

struct DeskLog<F> {
    desk: Arc<Desk>,
    stored: F,
}

impl<F: Fn() + Send + Sync + 'static> Log for DeskLog<F> {
    fn holding(&self, key: &[u8; 32], since: Since) -> Result<FieldHolding, String> {
        self.desk.live_holding(key, since)
    }

    fn records(
        &self,
        key: &[u8; 32],
        events: Vec<[u8; 16]>,
        limit: usize,
    ) -> Result<String, String> {
        self.desk.live_records(key, events, limit)
    }

    fn take(&self, key: &[u8; 32], records: String) -> Result<FieldTaken, String> {
        let taken = self.desk.take_live(key, records)?;
        if taken.added + taken.updated > 0 {
            (self.stored)();
        }
        Ok(taken)
    }
}

/// `192.168.1.20` or `192.168.1.20:7330`.
fn address(text: &str) -> Result<SocketAddr, String> {
    let text = text.trim();
    text.parse()
        .or_else(|_| {
            text.parse::<IpAddr>()
                .map(|ip| SocketAddr::new(ip, DEFAULT_PORT))
        })
        .map_err(|_| "type an address such as 192.168.1.20:7330".to_string())
}

/// Addresses of this computer the page offers.
pub fn addresses() -> Vec<String> {
    fathomlogger_live::own_addresses()
        .into_iter()
        .map(|ip| SocketAddr::new(ip, DEFAULT_PORT).to_string())
        .collect()
}

/// The fingerprint at `text`, before anything is sent there.
pub fn look(text: &str) -> Result<String, String> {
    fathomlogger_live::look(address(text)?)
}

impl Live {
    fn lock(&self) -> MutexGuard<'_, Running> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Start as `setup` says, in place of what ran. `stored` is called after
    /// contacts from elsewhere were saved.
    pub fn start(
        &self,
        desk: &Arc<Desk>,
        setup: &Setup,
        stored: impl Fn() + Send + Sync + 'static,
    ) -> Result<(), String> {
        let mut running = self.lock();
        *running = Running::Off;
        let since = share_start(&setup.since)?;
        let log = Arc::new(DeskLog {
            desk: Arc::clone(desk),
            stored,
        });
        *running = if setup.lead {
            let file = setup.key_file.as_ref().ok_or("choose an activation key")?;
            Running::Lead(Host::start(
                HostSetup {
                    listen: address(&setup.address)?,
                    name: setup.label.trim().into(),
                    activation: activation_key(file)?,
                    since,
                    dir: desk.live_folder(),
                },
                log,
            )?)
        } else {
            Running::Member(Member::start(&desk.live_folder(), since, log)?)
        };
        Ok(())
    }

    pub fn stop(&self) {
        *self.lock() = Running::Off;
    }

    pub fn view(&self) -> Option<LiveView> {
        match &*self.lock() {
            Running::Off => None,
            Running::Lead(host) => Some(LiveView {
                view: host.view(),
                key_file: None,
            }),
            Running::Member(member) => Some(LiveView {
                view: member.view(),
                key_file: member.key_file(),
            }),
        }
    }

    /// Something was logged. The others hear of it at their next comparison.
    pub fn nudge(&self) {
        // Never wait here: whoever holds the lock compares anyway.
        if let Ok(running) = self.0.try_lock() {
            if let Running::Member(member) = &*running {
                member.nudge();
            }
        }
    }

    fn lead<T>(&self, act: impl FnOnce(&Host) -> Result<T, String>) -> Result<T, String> {
        match &*self.lock() {
            Running::Lead(host) => act(host),
            _ => Err("this computer does not coordinate now".into()),
        }
    }

    pub fn invite(&self, open: bool) -> Result<(), String> {
        self.lead(|host| host.invite(open))
    }

    pub fn decide(&self, id: &str, accept: bool) -> Result<(), String> {
        self.lead(|host| {
            let here = host.decide(id, accept);
            here.then_some(())
                .ok_or_else(|| "that computer no longer asks".into())
        })
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        self.lead(|host| {
            let here = host.remove(id);
            here.then_some(())
                .ok_or_else(|| "that computer is no longer in the log".into())
        })
    }

    /// Send the code, after the operator compared the fingerprint.
    pub fn join(
        &self,
        desk: &Desk,
        at: &str,
        fingerprint: &str,
        code: &str,
        label: &str,
    ) -> Result<(), String> {
        let mut running = self.lock();
        *running = Running::Off;
        fathomlogger_live::join(&desk.live_folder(), address(at)?, fingerprint, code, label)
    }

    /// Leave the joined log. The contacts stay here.
    pub fn leave(&self, desk: &Desk) -> Result<(), String> {
        let mut running = self.lock();
        *running = Running::Off;
        fathomlogger_live::leave(&desk.live_folder())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::{now, Logged};
    use fathomlogger_core::EntryLine;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(found) = look() {
                return found;
            }
            assert!(Instant::now() < end, "never: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn an_address_may_leave_out_the_port() {
        assert_eq!(address(" 10.1.2.3 ").unwrap().port(), DEFAULT_PORT);
        assert_eq!(address("10.1.2.3:99").unwrap().port(), 99);
        for bad in ["", "tent", "10.1.2:7330", "0x7f.1"] {
            assert!(address(bad).is_err(), "{bad}");
        }
        for offered in addresses() {
            let found = address(&offered).unwrap();
            assert_eq!(fathomlogger_live::address::problem(found), None);
        }
    }

    #[test]
    fn two_windows_share_a_log_and_the_other_marks_follow() {
        let dir = std::env::temp_dir().join(format!("fathomlogger-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let key = dir.join("park.key");
        crate::share::new_key(&key).unwrap();
        let desk = |name: &str| Arc::new(Desk::open(&dir.join(name)).unwrap());
        let (a, b) = (desk("a.sqlite"), desk("b.sqlite"));
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = free.local_addr().unwrap().to_string();
        drop(free);
        let setup = |lead: bool| Setup {
            lead,
            key_file: lead.then(|| key.clone()),
            address: at.clone(),
            label: if lead { "Lead" } else { "Tent 2" }.into(),
            since: "2020-01-01T00:00".into(),
        };
        let (lead, tent) = (Live::default(), Live::default());
        assert!(lead.view().is_none());
        assert!(tent.invite(true).is_err());
        assert!(tent.start(&b, &setup(false), || {}).is_err(), "not joined");
        assert!(tent.view().is_none());
        lead.start(&a, &setup(true), || {}).unwrap();

        let print = look(&at).unwrap();
        lead.invite(true).unwrap();
        let code = lead.view().unwrap().view.invitation.unwrap().code;
        tent.join(&b, &at, &print, &code, "Tent 2").unwrap();
        let stored = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&stored);
        tent.start(&b, &setup(false), move || {
            count.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
        let id = lead.view().unwrap().view.asking[0].id.clone();
        lead.decide(&id, true).unwrap();
        assert!(lead.decide(&id, true).is_err());

        let line = EntryLine {
            call: "K1ABC".into(),
            freq_hz: Some(14_030_000),
            mode: "CW".into(),
            ..EntryLine::default()
        };
        assert!(matches!(
            a.log(&line, false, now()).unwrap(),
            Logged::Saved { .. }
        ));
        tent.nudge();
        until("the contact", || {
            tent.nudge();
            (b.search("K1ABC", 5).unwrap().len() == 1).then_some(())
        });
        until("the marks", || {
            (stored.load(Ordering::SeqCst) == 1).then_some(())
        });
        // The key that came over opens the same shared contacts here.
        let file = tent.view().unwrap().key_file.unwrap();
        assert_eq!(b.shared_contacts(&file).unwrap().shared, 1);
        let text = serde_json::to_string(&tent.view().unwrap()).unwrap();
        assert!(text.contains("\"onlyHere\":") && text.contains("\"keyFile\":"));

        lead.stop();
        assert!(look(&at).is_err());
        tent.leave(&b).unwrap();
        assert!(tent.start(&b, &setup(false), || {}).is_err());
        assert_eq!(b.search("K1ABC", 5).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
