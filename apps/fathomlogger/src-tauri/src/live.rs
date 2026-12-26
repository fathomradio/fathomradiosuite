//! Sharing the log over a private network while the window is open: as the
//! coordinator, as a computer that joined one, or directly with every other.
//! Off until the operator turns it on. The exchange itself is in `fathomlogger-live`.

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use fathomlogger_core::{FieldHolding, FieldTaken};
use fathomlogger_ipc::HealthItem;
use fathomlogger_live::{
    Host, HostSetup, Log, Member, Mesh, MeshSetup, Numbers, Since, Spot, State, View, DEFAULT_PORT,
};
use serde::Serialize;

use crate::desk::{activation_key, share_start, Desk};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Way {
    /// Coordinate.
    Lead,
    /// Go on with the coordinator that was joined.
    Join,
    /// Exchange with every other computer.
    Direct,
}

/// What the page keeps. Codes, keys and accepted computers stay out of it.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Setup {
    pub way: Way,
    /// The activation key's file. A computer that joined gets the key from
    /// the others, and has none here.
    pub key_file: Option<PathBuf>,
    /// The private address to listen at.
    pub address: String,
    pub label: String,
    /// UTC, as `2026-12-22T12:00`. Contacts made earlier stay private.
    pub since: String,
}

/// What a code is sent with.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct Join {
    pub address: String,
    pub fingerprint: String,
    pub code: String,
    pub label: String,
    /// Not to a coordinator.
    pub direct: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveView {
    #[serde(flatten)]
    view: View,
    /// The activation key that another computer sent, for the conflicts.
    key_file: Option<PathBuf>,
}

#[derive(Default)]
enum Running {
    #[default]
    Off,
    Lead(Host),
    Member(Member),
    Direct(Mesh),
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
        .map(|ip| crate::screens::free_port(SocketAddr::new(ip, DEFAULT_PORT)).to_string())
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
        let key = || -> Result<[u8; 32], String> {
            activation_key(setup.key_file.as_ref().ok_or("choose an activation key")?)
        };
        let (dir, name) = (desk.live_folder(), setup.label.trim().to_string());
        *running = match setup.way {
            Way::Lead => Running::Lead(Host::start(
                HostSetup {
                    listen: address(&setup.address)?,
                    name,
                    activation: key()?,
                    since,
                    dir,
                },
                log,
            )?),
            Way::Join => Running::Member(Member::start(&dir, since, log)?),
            Way::Direct => Running::Direct(Mesh::start(
                MeshSetup {
                    listen: address(&setup.address)?,
                    name,
                    activation: setup.key_file.is_some().then(key).transpose()?,
                    since,
                    dir,
                },
                log,
            )?),
        };
        Ok(())
    }

    pub fn stop(&self) {
        *self.lock() = Running::Off;
    }

    /// How live sharing stands, for the station panel. It names nobody.
    pub fn health(&self, now_ms: i64) -> Option<HealthItem> {
        let view = self.view()?.view;
        let heard = view.computers.iter().filter(|c| !c.own);
        let reached = matches!(view.state, State::Together | State::Behind)
            || heard.filter_map(|c| c.heard).any(|s| s < 60);
        Some(HealthItem {
            kind: "shared_log".into(),
            waiting: u32::try_from(view.only_here).unwrap_or(u32::MAX),
            review: u32::try_from(view.conflicts).unwrap_or(u32::MAX),
            last_ok_ms: reached.then_some(now_ms),
            problem: match view.state {
                State::Lost => "the coordinator does not answer".into(),
                _ if view.problem.is_some() => "sharing has a problem".into(),
                _ => String::new(),
            },
        })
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
            Running::Direct(mesh) => Some(LiveView {
                view: mesh.view(),
                key_file: mesh.key_file(),
            }),
        }
    }

    /// Write the final log, once every computer that joined is here and holds
    /// the same. A computer that is gone for good is removed first, so
    /// someone decided about its contacts.
    pub fn export_final(
        &self,
        desk: &Desk,
        key_file: &Path,
        file: &Path,
    ) -> Result<String, String> {
        let view = self
            .view()
            .ok_or("the final log needs the log to be shared over the network now")?
            .view;
        if let Some(why) = unsettled(&view) {
            return Err(why);
        }
        let mut names: Vec<String> = view.computers.iter().map(|c| c.name.clone()).collect();
        // The one that lets others in does not list itself.
        if !view.computers.iter().any(|c| c.own) {
            names.push(view.lead.clone());
        }
        desk.export_final(&activation_key(key_file)?, view.shared, &names, file)
    }

    /// Something was logged. The others hear of it at their next comparison.
    pub fn nudge(&self) {
        // Never wait here: whoever holds the lock compares anyway.
        if let Ok(running) = self.0.try_lock() {
            match &*running {
                Running::Member(member) => member.nudge(),
                Running::Direct(mesh) => mesh.nudge(),
                Running::Off | Running::Lead(_) => {}
            }
        }
    }

    pub fn invite(&self, open: bool) -> Result<(), String> {
        match &*self.lock() {
            Running::Lead(host) => host.invite(open),
            Running::Direct(mesh) => mesh.invite(open),
            _ => Err("this computer lets nobody in now".into()),
        }
    }

    pub fn decide(&self, id: &str, accept: bool) -> Result<(), String> {
        let here = match &*self.lock() {
            Running::Lead(host) => host.decide(id, accept),
            Running::Direct(mesh) => mesh.decide(id, accept),
            _ => false,
        };
        here.then_some(())
            .ok_or_else(|| "that computer no longer asks".into())
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let here = match &*self.lock() {
            Running::Lead(host) => host.remove(id),
            Running::Direct(mesh) => mesh.remove(id),
            _ => false,
        };
        here.then_some(())
            .ok_or_else(|| "that computer is no longer in the log".into())
    }

    /// Hand a spot to the operator of another computer. None is the
    /// coordinator.
    pub fn pass(&self, to: Option<&str>, spot: Spot) -> Result<(), String> {
        match (&*self.lock(), to) {
            (Running::Lead(host), Some(to)) => host.pass(to, spot),
            (Running::Direct(mesh), Some(to)) => mesh.pass(to, spot),
            (Running::Member(member), to) => member.pass(to, spot),
            _ => Err("the log is not shared over the network now".into()),
        }
    }

    /// Who hands out the serial numbers of a contest. None while the log is
    /// not shared over the network.
    pub fn numbers(&self) -> Option<Result<Numbers, String>> {
        match &*self.lock() {
            Running::Off => None,
            Running::Lead(host) => Some(Ok(host.numbers())),
            Running::Member(member) => Some(member.numbers()),
            Running::Direct(mesh) => Some(mesh.numbers()),
        }
    }

    /// The operator is done with a spot that was handed over.
    pub fn put_away(&self, id: &str) {
        match &*self.lock() {
            Running::Lead(host) => host.put_away(id),
            Running::Direct(mesh) => mesh.put_away(id),
            Running::Member(member) => member.put_away(id),
            Running::Off => {}
        }
    }

    /// Send the code, after the operator compared the fingerprint.
    pub fn join(&self, desk: &Desk, join: &Join) -> Result<(), String> {
        let mut running = self.lock();
        *running = Running::Off;
        let send = if join.direct {
            Mesh::join
        } else {
            fathomlogger_live::join
        };
        send(
            &desk.live_folder(),
            address(&join.address)?,
            &join.fingerprint,
            &join.code,
            &join.label,
        )
    }

    /// Leave the log. The contacts stay here.
    pub fn leave(&self, desk: &Desk, direct: bool) -> Result<(), String> {
        let mut running = self.lock();
        match (std::mem::take(&mut *running), direct) {
            (Running::Direct(mesh), true) => mesh.leave(),
            (_, true) => Mesh::forget(&desk.live_folder()),
            (_, false) => fathomlogger_live::leave(&desk.live_folder()),
        }
    }
}

/// Why a log is not final yet.
fn unsettled(view: &View) -> Option<String> {
    if view.conflicts > 0 {
        return Some(format!(
            "settle the conflicts first. {} left",
            view.conflicts
        ));
    }
    let leads = view.state == State::Open;
    // Everyone else was removed, so this log is all there is.
    if view.verified || (leads && view.computers.is_empty() && view.problem.is_none()) {
        return None;
    }
    let missing: Vec<&str> = view
        .computers
        .iter()
        .filter(|c| !c.own && (c.behind != Some(0) || c.heard.is_none_or(|s| s > 15)))
        .map(|c| c.name.as_str())
        .collect();
    let who = if missing.is_empty() {
        "the others were not checked just now".to_string()
    } else {
        format!("not checked to hold the same: {}", missing.join(", "))
    };
    Some(format!(
        "{who}. Wait until every computer is here and has everything, or remove one that is gone for good"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::{now, ContestSetup, Logged};
    use fathomlogger_core::{Claims, EntryLine, Multiplier};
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
    fn a_log_is_final_only_when_every_computer_is_accounted_for() {
        let computer = |name: &str, behind, heard| fathomlogger_live::Computer {
            id: name.into(),
            name: name.into(),
            behind,
            heard,
            own: false,
        };
        let view = |verified, conflicts, computers| View {
            state: State::Open,
            problem: None,
            address: String::new(),
            fingerprint: None,
            lead: "Lead".into(),
            invitation: None,
            asking: Vec::new(),
            computers,
            shared: 3,
            only_here: 0,
            conflicts,
            verified,
            changes: 0,
            direct: false,
            passed: Vec::new(),
        };
        let here = || computer("Tent 2", Some(0), Some(1));
        assert_eq!(unsettled(&view(true, 0, vec![here()])), None);
        let gone = view(
            false,
            0,
            vec![here(), computer("Tent 3", Some(0), Some(90))],
        );
        let why = unsettled(&gone).unwrap();
        assert!(why.contains("Tent 3") && !why.contains("Tent 2"), "{why}");
        for late in [
            computer("Tent 3", Some(2), Some(1)),
            computer("Tent 3", None, None),
        ] {
            assert!(unsettled(&view(false, 0, vec![late])).is_some());
        }
        assert!(unsettled(&view(true, 1, vec![here()])).is_some());
        // Everyone else was removed.
        assert_eq!(unsettled(&view(false, 0, vec![])), None);
        // One that joined cannot say so for the others.
        let member = View {
            state: State::Lost,
            ..view(false, 0, vec![])
        };
        assert!(unsettled(&member).is_some());
    }

    #[test]
    fn two_windows_share_a_log_and_the_other_marks_follow() {
        for direct in [false, true] {
            share(direct);
        }
    }

    fn share(direct: bool) {
        let name = format!("fathomlogger-live-{direct}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let key = dir.join("park.key");
        crate::share::new_key(&key).unwrap();
        let desk = |name: &str| Arc::new(Desk::open(&dir.join(name)).unwrap());
        let (a, b) = (desk("a.sqlite"), desk("b.sqlite"));
        let free = || {
            let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            free.local_addr().unwrap().to_string()
        };
        let (at, other) = (free(), free());
        let setup = |lead: bool| Setup {
            way: match (direct, lead) {
                (true, _) => Way::Direct,
                (false, true) => Way::Lead,
                (false, false) => Way::Join,
            },
            key_file: lead.then(|| key.clone()),
            address: if lead { &at } else { &other }.clone(),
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
        let join = Join {
            address: at.clone(),
            fingerprint: print,
            code,
            label: "Tent 2".into(),
            direct,
        };
        tent.join(&b, &join).unwrap();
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

        // A contest: the other's contacts are dupes, points and multipliers
        // here, and no serial number goes out twice.
        let contest = ContestSetup {
            id: "CQ-WPX-CW".into(),
            points: 1,
            multiplier: Multiplier::None,
            since: None,
            off_minutes: None,
            definition: fathomlogger_core::builtin_contests()
                .into_iter()
                .find(|d| d.id == "CQ-WPX-CW"),
            category: Some("MULTI-OP".into()),
            transmitters: Some("TWO".into()),
            overlay: None,
            station: None,
            transmitter: Some(1),
            until: None,
            claims: Claims::default(),
            sent_exchange: String::new(),
        };
        let serial = |live: &Live, desk: &Desk, band| {
            let (series, least) = desk.contest_series(&contest, Some(band)).unwrap().unwrap();
            let numbers = live.numbers().unwrap().unwrap();
            numbers.next(&series, least).unwrap()
        };
        let theirs = serial(&tent, &b, "20M");
        assert_eq!((theirs, serial(&lead, &a, "20M")), (1, 2));
        assert_eq!(serial(&lead, &a, "40M"), 1);
        let worked = EntryLine {
            call: "W1AMXY".into(),
            exchange_sent: "001".into(),
            exchange_rcvd: "4".into(),
            ..line.clone()
        };
        let saved = b.log_in(&worked, false, now(), Some(&contest)).unwrap();
        assert!(matches!(saved, Logged::Saved { .. }));
        until("the contest contact", || {
            tent.nudge();
            (a.contest(&contest, now()).unwrap().qsos == 1).then_some(())
        });
        let check = a.check_in(&worked, now(), Some(&contest)).unwrap();
        assert!(check.dupe.is_some());
        let view = |desk: &Desk| {
            let view = desk.contest(&contest, now()).unwrap();
            (view.qsos, view.points, view.multipliers, view.next_serials)
        };
        assert_eq!(view(&a), view(&b));
        let sent = a.contest(&contest, now()).unwrap().next_serials.unwrap();
        assert_eq!(sent["20M"], 2);
        let of = check.dupe.unwrap().id;
        let copy = a.contact(of).unwrap();
        assert!(
            serde_json::to_string(&copy).unwrap().contains("001"),
            "{copy:?}"
        );

        // Final only while both hold the same.
        let out = dir.join("final.adi");
        assert!(Live::default().export_final(&a, &key, &out).is_err());
        let said = until("the final log", || lead.export_final(&a, &key, &out).ok());
        assert!(said.starts_with("Exported 2 shared contacts"), "{said}");
        let adif = std::fs::read_to_string(&out).unwrap();
        let list = std::fs::read_to_string(dir.join("final.manifest.json")).unwrap();
        assert!(adif.contains("K1ABC"));
        let list: serde_json::Value = serde_json::from_str(&list).unwrap();
        let mut names: Vec<_> = list["computers"].as_array().unwrap().iter().collect();
        names.sort_by_key(|n| n.to_string());
        assert_eq!(names, ["Lead", "Tent 2"]);
        // Both can be from the same second, so their order says nothing.
        let calls = list["contacts"].as_array().unwrap().iter();
        let mut calls: Vec<_> = calls.map(|c| c["call"].as_str().unwrap()).collect();
        calls.sort_unstable();
        assert_eq!(calls, ["K1ABC", "W1AMXY"]);
        // The other's file lists the same contact and version.
        let theirs = dir.join("theirs.adi");
        until("their final log", || {
            tent.export_final(&b, &file, &theirs).ok()
        });
        let text = std::fs::read_to_string(dir.join("theirs.manifest.json")).unwrap();
        let other: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(other["contacts"], list["contacts"]);
        assert_eq!(other["adifSha256"], list["adifSha256"]);

        // A view that says otherwise holds it back. See the test of the rule.
        // Without the others, once removed, this log is all there is.
        tent.stop();
        let id = lead.view().unwrap().view.computers;
        let id = id.iter().find(|c| !c.own).unwrap().id.clone();
        lead.remove(&id).unwrap();
        lead.export_final(&a, &key, &out).unwrap();

        lead.stop();
        assert!(look(&at).is_err());
        tent.leave(&b, direct).unwrap();
        assert!(tent.start(&b, &setup(false), || {}).is_err());
        assert_eq!(b.search("K1ABC", 5).unwrap().len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
