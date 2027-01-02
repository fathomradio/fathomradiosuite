//! Laptops with real log files that exchange over real TLS connections on
//! loopback. The table of interruptions and the release test are from
//! `docs/roadmap.md`, phase 7.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use fathom_pairing::client::{Client, Failure};
use fathomlogger_core::{
    Band, Callsign, FieldHolding, FieldTaken, LogbookStore, Mode, Qso, QsoChange, QsoId, UtcDate,
    UtcTime,
};
use fathomlogger_db::SqliteLogbook;
use fathomlogger_live::{
    join, leave, look, Host, HostSetup, Log, Member, Numbers, Place, Spot, State, View,
};

#[path = "live/direct.rs"]
mod direct;

const KEY: [u8; 32] = [7; 32];

fn since() -> (UtcDate, UtcTime) {
    (
        UtcDate::parse_adif("20261222").unwrap(),
        UtcTime::parse_adif("1200").unwrap(),
    )
}

/// What goes wrong while the coordinator stores contacts, once.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    BeforeCommit,
    AfterCommit,
}

/// A log file, opened as the app opens it.
struct Book {
    db: Mutex<SqliteLogbook>,
    fault: Mutex<Option<Fault>>,
}

impl Book {
    fn open(path: &Path) -> Arc<Self> {
        Arc::new(Self {
            db: Mutex::new(SqliteLogbook::open(path).unwrap()),
            fault: Mutex::default(),
        })
    }

    fn with<T>(&self, act: impl FnOnce(&mut SqliteLogbook) -> T) -> T {
        act(&mut self.db.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn log(&self, n: usize) -> QsoId {
        self.with(|db| db.insert_qso(&contact(n)).unwrap())
    }

    fn note(&self, id: QsoId, text: &str) {
        self.with(|db| {
            let mut qso = db.get_qso(id).unwrap().unwrap();
            qso.comment = Some(text.into());
            db.change_qsos(&[QsoChange::Update(id, Box::new(qso))])
                .unwrap();
        });
    }

    /// The comments, which tell the contacts apart, in order.
    fn notes(&self) -> Vec<String> {
        let mut all: Vec<_> = self.with(|db| {
            let rows = db.contacts().unwrap();
            rows.into_iter().map(|q| q.comment.unwrap()).collect()
        });
        all.sort();
        all
    }

    fn row(&self, text: &str) -> QsoId {
        self.with(|db| {
            let rows = db.contacts().unwrap();
            let found = rows.iter().find(|q| q.comment.as_deref() == Some(text));
            found.unwrap_or_else(|| panic!("{text}")).id.unwrap()
        })
    }
}

impl Log for Book {
    fn holding(&self, key: &[u8; 32], since: (UtcDate, UtcTime)) -> Result<FieldHolding, String> {
        self.with(|db| db.field_holding(key, since))
            .map_err(|e| e.to_string())
    }

    fn records(
        &self,
        key: &[u8; 32],
        events: Vec<[u8; 16]>,
        limit: usize,
    ) -> Result<String, String> {
        self.with(|db| db.field_records(key, &events, limit))
            .map_err(|e| e.to_string())
    }

    fn take(&self, key: &[u8; 32], records: String) -> Result<FieldTaken, String> {
        let fault = self.fault.lock().unwrap().take();
        if fault == Some(Fault::BeforeCommit) {
            std::process::abort();
        }
        let done = self
            .with(|db| db.take_field(key, &records))
            .map_err(|e| e.to_string());
        if fault == Some(Fault::AfterCommit) {
            std::process::abort();
        }
        done
    }
}

/// Fictional contacts, each with its own minute, operator and park.
fn contact(n: usize) -> Qso {
    let call = ["K1ABC", "K1ABD", "W1AMXY", "W1AMXT"][n % 4];
    let mut qso = Qso::new(
        Callsign::parse(call).unwrap(),
        UtcDate::parse_adif("20261222").unwrap(),
        UtcTime::parse_adif(&format!("{:02}{:02}", 13 + n / 60, n % 60)).unwrap(),
    );
    qso.band = Some([Band::M20, Band::M40][n % 2]);
    qso.mode = Some(Mode::Cw);
    qso.station_call = Some(Callsign::parse("N0CALL").unwrap());
    qso.operator = Some(Callsign::parse(["K1AMXT", "K1ABD"][n % 2]).unwrap());
    qso.my_sig = Some("POTA".into());
    qso.my_sig_info = Some("US-9998".into());
    qso.comment = Some(format!("contact {n:03}"));
    qso
}

/// A summit that one operator hears and another can work.
fn summit() -> Spot {
    Spot {
        call: "K1ABC/P".into(),
        freq_hz: 14_062_000,
        mode: "CW".into(),
        grid: None,
        places: vec![Place {
            program: "SOTA".into(),
            reference: "W1/XX-001".into(),
        }],
        comment: String::new(),
    }
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("live-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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

fn setup(dir: &Dir, listen: SocketAddr) -> HostSetup {
    HostSetup {
        listen,
        name: "Lead tent".into(),
        activation: KEY,
        since: since(),
        dir: dir.at("lead"),
    }
}

fn host(dir: &Dir, book: &Arc<Book>, listen: SocketAddr) -> Host {
    Host::start(setup(dir, listen), Arc::clone(book) as _).unwrap()
}

fn free() -> SocketAddr {
    "127.0.0.1:0".parse().unwrap()
}

/// The whole way in: compare, send the code, accept.
fn pair(host: &Host, dir: &Path, name: &str) {
    let print = look(host.addr()).unwrap();
    assert_eq!(host.view().fingerprint.as_ref(), Some(&print));
    host.invite(true).unwrap();
    let code = host.view().invitation.unwrap().code;
    join(dir, host.addr(), &print, &code, name).unwrap();
    let asking = host.view().asking;
    assert_eq!(asking.last().unwrap().name, name);
    assert!(host.decide(&asking.last().unwrap().id, true));
}

fn member(dir: &Path, book: &Arc<Book>) -> Member {
    Member::start(dir, since(), Arc::clone(book) as _).unwrap()
}

fn together(member: &Member, shared: usize) -> View {
    member.nudge();
    until("the same on both", || {
        let view = member.view();
        (view.state == State::Together && view.shared == shared && view.only_here == 0)
            .then_some(view)
    })
}

#[test]
fn two_laptops_pass_the_release_test() {
    let dir = Dir::new("release");
    let (a_file, b_file) = (dir.at("a.sqlite"), dir.at("b.sqlite"));
    let (a, b) = (Book::open(&a_file), Book::open(&b_file));
    let lead = host(&dir, &a, free());
    let listen = lead.addr();
    pair(&lead, &dir.at("b"), "Tent 2");
    let second = member(&dir.at("b"), &b);
    together(&second, 0);
    // One of them counts for both, also when they ask at once.
    let ask = |numbers: &dyn Fn() -> Numbers| {
        let next = |_| numbers().next("CQ-WPX-CW", 7).unwrap();
        (0..10).map(next).collect::<Vec<u32>>()
    };
    let given = std::thread::scope(|all| {
        let own = all.spawn(|| ask(&|| lead.numbers()));
        let theirs = all.spawn(|| ask(&|| second.numbers().unwrap()));
        let mut given = own.join().unwrap();
        given.extend(theirs.join().unwrap());
        given.sort_unstable();
        given
    });
    assert_eq!(given, (7..27).collect::<Vec<u32>>());
    drop(lead);
    until("nobody to ask", || match second.numbers() {
        Err(_) => Some(()),
        Ok(numbers) => numbers.next("CQ-WPX-CW", 1).err().map(|_| ()),
    });
    drop(second);

    // 25 different contacts each, apart, and one from before the activation.
    let mut early = contact(200);
    early.time_on = UtcTime::parse_adif("0100").unwrap();
    a.with(|db| db.insert_qso(&early).unwrap());
    for n in 0..25 {
        a.log(n);
        b.log(100 + n);
    }
    drop(b);
    let b = Book::open(&b_file);
    // The member comes back first, and says that it is alone.
    let second = member(&dir.at("b"), &b);
    let alone = until("lost", || {
        let view = second.view();
        (view.state == State::Lost && view.shared == 25).then_some(view)
    });
    assert_eq!(alone.only_here, 25);
    assert!(!alone.verified && alone.problem.is_some());

    let lead = host(&dir, &a, listen);
    assert_eq!(lead.view().computers[0].behind, None, "not compared yet");
    let view = together(&second, 50);
    assert_eq!(view.lead, "Lead tent");
    assert_eq!((a.notes().len(), b.notes().len()), (51, 50));
    assert_eq!(a.notes()[..50], b.notes()[..]);
    let shown = lead.view();
    assert_eq!((shown.shared, shown.only_here), (50, 0));
    assert_eq!(shown.computers[0].name, "Tent 2");
    assert_eq!(shown.computers[0].behind, Some(0));
    assert!(shown.verified && second.view().verified);

    // Both bundles twice more, as they went over the line.
    for (from, to) in [(&a, &b), (&b, &a)] {
        let events: Vec<_> = from
            .holding(&KEY, since())
            .unwrap()
            .contacts
            .into_keys()
            .collect();
        let sent = from.records(&KEY, events, usize::MAX).unwrap();
        for _ in 0..2 {
            let again = to.take(&KEY, sent.clone()).unwrap();
            assert_eq!((again.added, again.updated, again.held.len()), (0, 0, 50));
        }
    }
    assert_eq!((a.notes().len(), b.notes().len()), (51, 50));

    // The same contact changed on both while apart: one conflict, both sides.
    drop(lead);
    a.note(a.row("contact 003"), "changed on A");
    b.note(b.row("contact 003"), "changed on B");
    let lead = host(&dir, &a, listen);
    second.nudge();
    let review = until("a conflict", || {
        let review = b.with(|db| db.field_review(&KEY).unwrap());
        (!review.conflicts.is_empty()).then_some(review)
    });
    assert_eq!((review.shared, review.conflicts.len()), (50, 1));
    let sides: Vec<_> = review.conflicts[0]
        .choices
        .iter()
        .map(|c| c.qso.comment.clone().unwrap())
        .collect();
    assert!(sides.contains(&"changed on A".into()) && sides.contains(&"changed on B".into()));
    // Each goes on showing its own, and nobody calls the logs verified.
    assert!(a.notes().contains(&"changed on A".into()));
    assert!(b.notes().contains(&"changed on B".into()));
    together(&second, 50);
    assert!(!lead.view().verified);
    // The other side's change reaches the lead a moment after the first.
    until("the conflict at the lead", || {
        (lead.view().conflicts == 1).then_some(())
    });
    assert!(!lead.view().verified);

    let kept = review.conflicts[0]
        .choices
        .iter()
        .find(|c| c.qso.comment.as_deref() == Some("changed on B"))
        .unwrap()
        .version;
    b.with(|db| {
        db.resolve_field(&KEY, &review.conflicts[0].event, &kept)
            .unwrap()
    });
    second.nudge();
    until("settled on both", || {
        a.notes().contains(&"changed on B".into()).then_some(())
    });
    until("verified", || lead.view().verified.then_some(()));

    // Logging goes on without the coordinator, and it takes all of it later.
    drop(lead);
    for n in 25..30 {
        b.log(100 + n);
    }
    second.nudge();
    until("only here", || (second.view().only_here == 5).then_some(()));
    let lead = host(&dir, &a, listen);
    together(&second, 55);
    assert!(until("verified", || Some(lead.view())).conflicts == 0);
    assert_eq!(
        a.notes()[..],
        {
            let mut all = b.notes();
            all.push("contact 200".into());
            all.sort();
            all
        }[..]
    );

    // The club's ADIF keeps who logged, for which call and from which park.
    let rows = a.with(|db| db.contacts().unwrap());
    let text = fathomlogger_adif::write(&fathomlogger_adif::AdifFile::export(&rows, "0", &[]));
    let back = fathomlogger_adif::parse(&text).unwrap().qsos().unwrap();
    assert_eq!(back.len(), 56);
    for qso in &back {
        let was = rows
            .iter()
            .find(|q| q.time_on == qso.time_on && q.call == qso.call);
        let was = was.unwrap();
        assert_eq!(qso.operator, was.operator);
        assert_eq!(qso.station_call.as_ref().unwrap().as_str(), "N0CALL");
        assert_eq!(qso.my_sig_info, was.my_sig_info);
        assert!(qso.my_sig_info.is_some());
    }
}

const DIE: &str = "FATHOMLOGGER_LIVE_TEST_DIE";
const DIE_IN: &str = "FATHOMLOGGER_LIVE_TEST_DIR";
const DIE_AT: &str = "FATHOMLOGGER_LIVE_TEST_ADDR";

/// Not a test on its own: the coordinator that
/// [`dies`] starts and that ends itself, as a crash would, while it stores contacts.
#[test]
fn coordinator_that_dies() {
    let Some(when) = std::env::var_os(DIE) else {
        return;
    };
    let dir = PathBuf::from(std::env::var_os(DIE_IN).unwrap());
    let book = Book::open(&dir.join("a.sqlite"));
    *book.fault.lock().unwrap() = Some(if when == "before" {
        Fault::BeforeCommit
    } else {
        Fault::AfterCommit
    });
    let listen = std::env::var(DIE_AT).unwrap().parse().unwrap();
    let dir = std::mem::ManuallyDrop::new(Dir(dir));
    let _lead = host(&dir, &book, listen);
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn a_coordinator_that_dies_before_it_commits_loses_nothing() {
    dies("before", 0);
}

#[test]
fn a_coordinator_that_dies_after_it_commits_repeats_nothing() {
    dies("after", 1);
}

fn dies(when: &str, stored: usize) {
    let dir = Dir::new(&format!("dies-{when}"));
    let (a_file, b_file) = (dir.at("a.sqlite"), dir.at("b.sqlite"));
    let lead = host(&dir, &Book::open(&a_file), free());
    let listen = lead.addr();
    pair(&lead, &dir.at("b"), "Tent 2");
    drop(lead);

    // Committed here, and the app ended before it sent anything.
    Book::open(&b_file).log(1);
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "coordinator_that_dies"])
        .env(DIE, when)
        .env(DIE_IN, &dir.0)
        .env(DIE_AT, listen.to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let b = Book::open(&b_file);
    let second = member(&dir.at("b"), &b);
    let ended = until("the coordinator died", || child.try_wait().unwrap());
    assert!(!ended.success());
    let view = until("noticed", || {
        let view = second.view();
        (view.state == State::Lost && view.shared == 1).then_some(view)
    });
    assert_eq!(view.only_here, 1, "no receipt, so not counted as copied");
    let a = Book::open(&a_file);
    assert_eq!(a.notes().len(), stored, "{when}");

    // Nothing new is logged. It is repaired by the next comparison.
    let lead = host(&dir, &a, listen);
    until("repaired", || {
        let view = second.view();
        (view.state == State::Together && view.only_here == 0).then_some(())
    });
    assert_eq!(a.notes(), ["contact 001"]);
    // And it is on the disk, after both start again.
    drop((lead, second, a, b));
    for file in [&a_file, &b_file] {
        assert_eq!(Book::open(file).notes(), ["contact 001"], "{when}");
    }
}

#[test]
fn a_restored_backup_and_logs_with_equal_totals_are_repaired() {
    let dir = Dir::new("restored");
    let (a_file, b_file) = (dir.at("a.sqlite"), dir.at("b.sqlite"));
    let (a, b) = (Book::open(&a_file), Book::open(&b_file));
    let lead = host(&dir, &a, free());
    let listen = lead.addr();
    pair(&lead, &dir.at("b"), "Tent 2");
    let second = member(&dir.at("b"), &b);
    a.log(1);
    together(&second, 1);
    // The coordinator is put back to this moment later.
    drop(lead);
    drop(a);
    std::fs::copy(&a_file, dir.at("backup.sqlite")).unwrap();

    let a = Book::open(&a_file);
    let lead = host(&dir, &a, listen);
    b.log(2);
    b.log(3);
    a.log(4);
    together(&second, 4);
    b.note(b.row("contact 001"), "corrected");
    b.with(|db| {
        let rows = db.contacts().unwrap();
        let gone = rows
            .iter()
            .find(|q| q.comment.as_deref() == Some("contact 004"));
        db.change_qsos(&[QsoChange::Delete(gone.unwrap().id.unwrap())])
            .unwrap();
    });
    second.nudge();
    until("the deletion arrived", || {
        (a.notes().len() == 3).then_some(())
    });
    together(&second, 4);
    drop(lead);
    drop(a);

    for end in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(dir.at(&format!("a.sqlite{end}")));
    }
    std::fs::copy(dir.at("backup.sqlite"), &a_file).unwrap();
    let a = Book::open(&a_file);
    // As many as the other had when the backup was made, but not the same.
    a.log(5);
    assert_eq!(a.notes(), ["contact 001", "contact 005"]);
    let lead = host(&dir, &a, listen);
    together(&second, 5);
    let all = ["contact 002", "contact 003", "contact 005", "corrected"];
    assert_eq!(a.notes(), all);
    assert_eq!(b.notes(), all, "the confirmed deletion stays");
    until("verified", || lead.view().verified.then_some(()));
}

#[test]
fn a_long_log_arrives_in_parts_and_one_bad_contact_is_named() {
    let dir = Dir::new("long");
    let (a, b) = (
        Book::open(&dir.at("a.sqlite")),
        Book::open(&dir.at("b.sqlite")),
    );
    // Four messages' worth each way.
    for (book, from) in [(&a, 0), (&b, 300)] {
        for n in 0..200 {
            let mut qso = contact(from + n);
            qso.name = Some("x".repeat(9_000));
            book.with(|db| db.insert_qso(&qso).unwrap());
        }
    }
    // The coordinator already has one of them in another activation.
    let mut qso = contact(600);
    qso.id = None;
    a.with(|db| db.save_field(&[8; 32], [9; 16], qso.clone()).unwrap());
    b.with(|db| db.save_field(&KEY, [9; 16], qso).unwrap());
    let lead = host(&dir, &a, free());
    pair(&lead, &dir.at("b"), "Tent 2");
    let second = member(&dir.at("b"), &b);
    let view = until("all but one", || {
        let view = second.view();
        (view.state == State::Behind).then_some(view)
    });
    let why = view.problem.unwrap();
    assert!(why.starts_with("1 contact could not be exchanged"), "{why}");
    until("counted", || (second.view().only_here == 1).then_some(()));
    assert!(!lead.view().verified);
    assert_eq!((a.notes().len(), b.notes().len()), (401, 401));
}

#[test]
fn nothing_is_told_or_taken_without_the_operators_yes() {
    let dir = Dir::new("access");
    let a = Book::open(&dir.at("a.sqlite"));
    let b = Book::open(&dir.at("b.sqlite"));
    a.log(1);
    b.log(2);
    let lead = host(&dir, &a, free());
    let (addr, print) = (lead.addr(), look(lead.addr()).unwrap());
    let b_dir = dir.at("b");
    assert!(join(&b_dir, addr, &print, "", "Tent 2").is_err(), "no code");
    lead.invite(true).unwrap();
    assert!(join(&b_dir, addr, &print, "22222222", "Tent 2").is_err());
    assert!(
        Member::start(&b_dir, since(), b.clone()).is_err(),
        "nothing kept"
    );
    let code = lead.view().invitation.unwrap().code;
    // Someone else at this address: the code is not sent.
    let stranger = join(&b_dir, addr, "0000", &code, "Tent 2").unwrap_err();
    assert!(stranger.contains("certificate"), "{stranger}");
    assert!(lead.view().invitation.is_some());
    join(&b_dir, addr, &print, &code, "Tent 2").unwrap();
    assert!(lead.view().invitation.is_none(), "a code works once");

    let second = member(&b_dir, &b);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(second.view().state, State::Waiting);
    assert_eq!((a.notes().len(), b.notes().len()), (1, 1));
    assert!(second.key_file().is_none());
    assert!(lead.decide(&lead.view().asking[0].id, true));
    until("in", || (b.notes().len() == 2).then_some(()));
    until("in", || (a.notes().len() == 2).then_some(()));
    let key = second.key_file().unwrap();
    assert_eq!(std::fs::read(&key).unwrap(), KEY);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for file in [key, b_dir.join("member.json")] {
            let mode = std::fs::metadata(file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    // Taken out: it stops, says so, and keeps logging and its contacts.
    assert!(lead.remove(&lead.view().computers[0].id));
    let view = until("removed", || {
        second.nudge();
        let view = second.view();
        (view.state == State::Removed).then_some(view)
    });
    assert!(view.problem.unwrap().contains("took this computer out"));
    b.log(3);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!((a.notes().len(), b.notes().len()), (2, 3));
    drop(second);
    leave(&b_dir).unwrap();
    assert!(Member::start(&b_dir, since(), b.clone()).is_err());

    // Refused by the operator, and then a computer that leaves by itself.
    lead.invite(true).unwrap();
    let code = lead.view().invitation.unwrap().code;
    join(&b_dir, addr, &print, &code, "Tent 2").unwrap();
    let second = member(&b_dir, &b);
    assert!(lead.decide(&lead.view().asking[0].id, false));
    let view = until("refused", || {
        second.nudge();
        let view = second.view();
        (view.state == State::Removed).then_some(view)
    });
    assert!(view.problem.unwrap().contains("did not accept"));
    drop(second);
    pair(&lead, &b_dir, "Tent 2");
    leave(&b_dir).unwrap();
    assert!(lead.view().computers.is_empty());
}

#[test]
fn a_key_is_good_for_one_activation_and_for_log_requests_only() {
    let dir = Dir::new("scope");
    let a = Book::open(&dir.at("a.sqlite"));
    a.log(1);
    let lead = host(&dir, &a, free());
    let addr = lead.addr();
    let print = look(addr).unwrap();
    pair(&lead, &dir.at("b"), "Tent 2");
    let saved = std::fs::read(dir.at("b").join("member.json")).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap();
    let mut client = Client::new(addr, &print);
    client.set_key("fathom-log", saved["key"].as_str().unwrap());
    let none = serde_json::json!({});
    for path in [
        "/tune",
        "/ptt",
        "/status.json",
        "/code",
        "/decide",
        "/remove",
        "/",
    ] {
        let answer = client.post::<serde_json::Value>(path, &none);
        assert!(
            matches!(answer, Err(Failure::Refused { status: 404, .. })),
            "{path}"
        );
    }
    // Noise is refused, and stores nothing.
    for path in ["/state", "/compare", "/take"] {
        for noise in [
            none.clone(),
            serde_json::json!({ "records": "no", "held": { "zz": "1" }, "sum": 1 }),
        ] {
            assert!(client.post::<serde_json::Value>(path, &noise).is_err());
        }
    }
    // An older release is told what to do.
    let old = serde_json::json!({ "protocol": 0, "sum": "" });
    let answer = client.post::<serde_json::Value>("/state", &old);
    assert!(answer.unwrap_err().to_string().contains("another release"));
    assert_eq!(a.notes().len(), 1);
    drop(lead);

    // The same laptop coordinates another activation: this key is unknown.
    let mut other = setup(&dir, addr);
    other.activation = [8; 32];
    let lead = Host::start(other, a.clone()).unwrap();
    assert!(lead.view().computers.is_empty());
    let mut client = Client::new(addr, &look(addr).unwrap());
    client.set_key("fathom-log", saved["key"].as_str().unwrap());
    let answer = client.post::<serde_json::Value>("/welcome", &none);
    assert!(matches!(answer, Err(Failure::Refused { status: 401, .. })));
}

#[test]
fn three_laptops_see_who_is_behind() {
    let dir = Dir::new("three");
    let books: Vec<_> = ["a", "b", "c"]
        .iter()
        .map(|n| Book::open(&dir.at(&format!("{n}.sqlite"))))
        .collect();
    let lead = host(&dir, &books[0], free());
    pair(&lead, &dir.at("b"), "Tent 2");
    pair(&lead, &dir.at("c"), "Tent 3");
    let second = member(&dir.at("b"), &books[1]);
    let third = member(&dir.at("c"), &books[2]);
    for (n, book) in books.iter().enumerate() {
        book.log(n);
    }
    second.nudge();
    third.nudge();
    until("three everywhere", || {
        books.iter().all(|b| b.notes().len() == 3).then_some(())
    });
    until("verified", || lead.view().verified.then_some(()));
    // A summit goes to one operator, by way of the coordinator, and no log
    // changes.
    let third_id = until("the list", || {
        let all = second.view().computers;
        let found = all.into_iter().find(|c| c.name == "Tent 3");
        found.map(|c| c.id)
    });
    second.pass(Some(&third_id), summit()).unwrap();
    let passed = until("the summit", || {
        third.nudge();
        third.view().passed.pop()
    });
    assert_eq!((&*passed.from, &passed.spot), ("Tent 2", &summit()));
    assert!(lead.view().passed.is_empty() && second.view().passed.is_empty());
    third.put_away(&passed.id);
    third.nudge();
    second.pass(None, summit()).unwrap();
    until("at the lead", || {
        lead.view().passed.pop().filter(|p| p.from == "Tent 2")
    });
    lead.pass(&third_id, summit()).unwrap();
    let passed = until("from the lead", || {
        third.nudge();
        third.view().passed.pop()
    });
    assert_eq!(passed.from, "Lead tent");
    let mut nobody = summit();
    nobody.call.clear();
    assert!(lead.pass(&third_id, nobody).is_err());
    assert!(lead.pass("0", summit()).is_err());
    assert!(second.pass(Some("0"), summit()).is_err());
    assert!(books.iter().all(|b| b.notes().len() == 3));
    // One leaves the air. The others say what it misses, and since when.
    drop(third);
    books[0].log(10);
    together(&second, 4);
    let view = until("seen from the other tent", || {
        second.nudge();
        let view = second.view();
        view.computers
            .iter()
            .any(|c| c.name == "Tent 3" && c.behind == Some(1))
            .then_some(view)
    });
    assert!(!view.verified);
    assert!(view.computers.iter().any(|c| c.name == "Tent 2" && c.own));
    assert!(view.computers.iter().all(|c| c.heard.is_some()));
}
