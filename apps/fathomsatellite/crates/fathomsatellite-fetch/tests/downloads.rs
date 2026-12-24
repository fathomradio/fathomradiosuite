//! The rules for asking a site, with a made-up site and clock.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use fathomsatellite_fetch::{
    Answer, Failure, Get, Keeper, Login, NewFeed, Push, Sent, Store, View, Want, DAY, GAP,
    MAX_TEXT, OFFLINE_GAP, STALE,
};

const TLE: &str = include_str!("../../../examples/iss-2008.tle");
const T0: i64 = 1_800_000_000;

/// A folder that goes away with the test.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("satellite-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
    fn store(&self) -> Store {
        Store::open(&self.0).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn answer(status: u16, body: &str) -> Result<Answer, Failure> {
    Ok(Answer {
        status,
        body: body.into(),
        ..Answer::default()
    })
}

fn no_answer(reached: bool) -> Result<Answer, Failure> {
    let why = "cable".into();
    Err(Failure { why, reached })
}

#[test]
fn nothing_is_due_until_daily_refresh_is_turned_on() {
    let dir = Dir::new("due");
    let mut store = dir.store();
    assert!(store.due(T0).is_empty());
    store.set_daily(true).unwrap();
    let due = store.due(T0);
    assert_eq!(
        due,
        ["celestrak", "satnogs-elements", "satnogs-transmitters"]
    );
    store.switch("satnogs-elements", false).unwrap();
    store.begin("celestrak", T0).unwrap();
    store.finish("celestrak", T0, answer(200, TLE)).unwrap();
    assert_eq!(store.due(T0 + DAY - 1), ["satnogs-transmitters"]);
    drop(store);
    // All of it is still so after a restart.
    let store = dir.store();
    assert!(store.daily());
    assert_eq!(store.due(T0 + DAY), ["celestrak", "satnogs-transmitters"]);
}

#[test]
fn a_site_is_not_asked_again_for_two_hours_whatever_it_said() {
    let dir = Dir::new("gap");
    let mut store = dir.store();
    for (n, said) in [answer(200, TLE), answer(503, ""), no_answer(true)]
        .into_iter()
        .enumerate()
    {
        let now = T0 + n as i64 * DAY;
        store.begin("celestrak", now).unwrap();
        let _ = store.finish("celestrak", now, said);
        drop(store);
        store = dir.store();
        let early = store.begin("celestrak", now + GAP - 1).unwrap_err();
        assert!(early.contains("0 h 01 min"), "{early}");
        store.check("celestrak", now + GAP).unwrap();
    }
    // Stopped in the middle of a request, it does not ask again at once.
    let now = T0 + 5 * DAY;
    store.begin("celestrak", now).unwrap();
    drop(store);
    store = dir.store();
    assert!(store.begin("celestrak", now + 60).is_err());
    store.check("celestrak", now + GAP).unwrap();
    // With no site reached, the operator may try again at once.
    let now = T0 + 9 * DAY;
    store.begin("celestrak", now).unwrap();
    store
        .finish("celestrak", now, no_answer(false))
        .unwrap_err();
    store.check("celestrak", now).unwrap();
    // A clock that was wrong does not lock it for years.
    store.check("celestrak", T0 - 900 * DAY).unwrap();
}

#[test]
fn a_refusal_stops_the_whole_site_until_the_operator_asks() {
    let dir = Dir::new("halt");
    let mut store = dir.store();
    store.set_daily(true).unwrap();
    for status in [301, 401, 403, 404, 429, 500, 503] {
        store = {
            drop(store);
            let _ = std::fs::remove_dir_all(&dir.0);
            dir.store()
        };
        store.set_daily(true).unwrap();
        store.begin("satnogs-elements", T0).unwrap();
        let wrong = store
            .finish("satnogs-elements", T0, answer(status, ""))
            .unwrap_err();
        assert!(wrong.starts_with("db.satnogs.org "), "{wrong}");
        assert!(store.standing("satnogs-elements").halted);
        // Not even its other file, and not days later.
        assert!(store.begin("satnogs-transmitters", T0 + 60).is_err());
        assert_eq!(store.due(T0 + 9 * DAY), ["celestrak"], "{status}");
        // The operator asks and it works, so daily refresh goes on.
        store.begin("satnogs-elements", T0 + GAP).unwrap();
        store
            .finish("satnogs-elements", T0 + GAP, answer(200, TLE))
            .unwrap();
        assert_eq!(
            store.due(T0 + 9 * DAY),
            ["celestrak", "satnogs-elements", "satnogs-transmitters"]
        );
    }
}

#[test]
fn without_a_network_it_tries_again_every_hour() {
    let dir = Dir::new("offline");
    let mut store = dir.store();
    store.set_daily(true).unwrap();
    store.switch("satnogs-elements", false).unwrap();
    store.switch("satnogs-transmitters", false).unwrap();
    store.begin("celestrak", T0).unwrap();
    store.finish("celestrak", T0, no_answer(false)).unwrap_err();
    assert!(store.due(T0 + OFFLINE_GAP - 1).is_empty());
    assert_eq!(store.due(T0 + OFFLINE_GAP), ["celestrak"]);
}

#[test]
fn the_last_good_file_stays_until_a_better_one_comes() {
    let dir = Dir::new("good");
    let mut store = dir.store();
    assert_eq!(store.text("celestrak").unwrap(), None);
    let first = store.begin("celestrak", T0).unwrap();
    assert_eq!(
        (first.etag, first.modified, first.login),
        (None, None, None)
    );
    let good = Answer {
        status: 200,
        body: TLE.into(),
        etag: Some("\"a\"".into()),
        modified: Some("today".into()),
        moved: None,
    };
    store.finish("celestrak", T0, Ok(good)).unwrap();
    let kept = store.standing("celestrak");
    assert_eq!((kept.count, kept.version, kept.good), (1, 1, Some(T0)));

    let mut now = T0;
    for bad in [
        answer(200, "<html>Down for maintenance</html>"),
        answer(200, ""),
        Ok(Answer {
            status: 200,
            body: vec![0xff, 0xfe],
            ..Answer::default()
        }),
        answer(500, "oops"),
        no_answer(true),
    ] {
        now += DAY;
        let want = store.begin("celestrak", now).unwrap();
        assert_eq!(want.etag.as_deref(), Some("\"a\""));
        assert_eq!(want.modified.as_deref(), Some("today"));
        store.finish("celestrak", now, bad).unwrap_err();
        let standing = store.standing("celestrak");
        assert!(standing.error.is_some());
        assert_eq!((standing.version, standing.good), (1, Some(T0)));
        assert_eq!(store.text("celestrak").unwrap().unwrap(), TLE);
    }
    // Nothing new is good news.
    now += DAY;
    store.begin("celestrak", now).unwrap();
    store.finish("celestrak", now, answer(304, "")).unwrap();
    let standing = store.standing("celestrak");
    assert_eq!((standing.version, standing.good), (1, Some(now)));
    assert_eq!((standing.count, standing.error), (1, None));
    // Without the file, "not changed" would leave nothing.
    std::fs::remove_file(store.path("celestrak")).unwrap();
    assert_eq!(store.begin("celestrak", now + DAY).unwrap().etag, None);
}

fn club(login: Option<Login>) -> NewFeed {
    NewFeed {
        name: "Club".into(),
        url: "https://example.org/club.tle".into(),
        login,
    }
}

#[test]
fn an_address_of_the_operator_is_kept_privately_and_removed_whole() {
    let dir = Dir::new("own");
    let mut store = dir.store();
    let token = Login::Token {
        token: "s3cret".into(),
    };
    let id = store.add(club(Some(token))).unwrap();
    assert!(store.add(club(None)).is_err(), "the same twice");
    let want = store.begin(&id, T0).unwrap();
    assert_eq!(want.login.as_deref(), Some("Bearer s3cret"));
    // Only that site gets it.
    assert_eq!(store.begin("celestrak", T0).unwrap().login, None);
    store.finish(&id, T0, answer(200, TLE)).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(dir.0.join("downloads.json")), 0o600);
    }
    let file = store.path(&id);
    assert!(file.exists());
    store.remove(&id).unwrap();
    assert!(!file.exists() && store.text(&id).is_err());
    let settings = std::fs::read_to_string(dir.0.join("downloads.json")).unwrap();
    assert!(!settings.contains("s3cret"));
    assert!(store.remove("celestrak").is_err());
    // A late answer for it is dropped.
    assert!(store.finish(&id, T0, answer(200, TLE)).is_err());
    assert!(!file.exists());
}

#[test]
fn one_folder_serves_one_program_and_damage_is_reported() {
    let dir = Dir::new("lock");
    let store = dir.store();
    let second = Store::open(&dir.0).err().unwrap();
    assert!(second.contains("using this folder already"), "{second}");
    drop(store);
    dir.store();
    std::fs::write(dir.0.join("downloads.json"), "{").unwrap();
    assert!(Store::open(&dir.0).is_err());
}

static NOW: AtomicI64 = AtomicI64::new(T0);

/// Gives the answers in turn, and remembers what was asked.
#[derive(Clone, Default)]
struct Fake {
    answers: Arc<Mutex<VecDeque<Result<Answer, Failure>>>>,
    asked: Arc<Mutex<Vec<String>>>,
    /// What was announced where, and how the site answers.
    said: Arc<Mutex<Vec<(String, String)>>>,
    takes: Arc<Mutex<VecDeque<Result<u16, Failure>>>>,
}

impl Get for Fake {
    fn get(&self, want: &Want) -> Result<Answer, Failure> {
        self.asked.lock().unwrap().push(want.url.clone());
        let next = self.answers.lock().unwrap().pop_front();
        next.unwrap_or_else(|| no_answer(false))
    }

    fn post(&self, to: &Push, text: &str) -> Result<u16, Failure> {
        // The answer first: a test holds the lock to keep the line busy.
        let next = self.takes.lock().unwrap().pop_front();
        self.said
            .lock()
            .unwrap()
            .push((to.url.clone(), text.into()));
        next.unwrap_or(Ok(200))
    }
}

fn wait_for(keeper: &Keeper, what: impl Fn(&[View]) -> bool) -> Vec<View> {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let view = keeper.view();
        if what(&view) {
            return view;
        }
        assert!(Instant::now() < end, "{view:#?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_keeper_asks_only_when_told_and_reads_changed_files() {
    let dir = Dir::new("keeper");
    let watched = std::env::temp_dir().join(format!("watched-{}.tle", std::process::id()));
    std::fs::write(&watched, TLE).unwrap();
    let fake = Fake::default();
    let keeper = Keeper::start(
        dir.store(),
        vec![watched.clone()],
        fake.clone(),
        Some(|| NOW.load(Ordering::SeqCst)),
    )
    .unwrap();
    let local = |v: &[View]| v.iter().find(|f| f.local).unwrap().clone();
    let first = local(&keeper.view());
    assert_eq!((first.standing.count, first.standing.version), (1, 1));
    assert_eq!(keeper.text(&first.id).unwrap().unwrap(), TLE);

    // A half-written file does not take the good one's place.
    std::fs::write(&watched, &TLE[..60]).unwrap();
    let view = wait_for(&keeper, |v| local(v).standing.error.is_some());
    assert_eq!(local(&view).standing.version, 1);
    assert_eq!(keeper.text(&first.id).unwrap().unwrap(), TLE);
    let two = format!("{TLE}\n{TLE}");
    std::fs::write(&watched, &two).unwrap();
    wait_for(&keeper, |v| local(v).standing.version == 2);
    assert_eq!(keeper.text(&first.id).unwrap().unwrap(), two);
    std::fs::remove_file(&watched).unwrap();
    wait_for(&keeper, |v| local(v).standing.error.is_some());
    assert_eq!(keeper.text(&first.id).unwrap().unwrap(), two);

    // Two looks at the clock have passed, and nobody was asked.
    assert!(fake.asked.lock().unwrap().is_empty());
    fake.answers
        .lock()
        .unwrap()
        .extend([answer(200, TLE), answer(403, "")]);
    assert_eq!(keeper.refresh(None).unwrap(), 3);
    let done = |v: &[View]| v.iter().all(|f| !f.busy);
    let view = wait_for(&keeper, |v| done(v) && v[0].standing.good.is_some());
    // The third shares its site with the one that refused.
    assert_eq!(fake.asked.lock().unwrap().len(), 2);
    assert_eq!(view[0].wait, GAP);
    assert!(keeper.refresh(Some("celestrak")).is_err());
    assert!(keeper.refresh(Some("nothing")).is_err());
    assert_eq!(keeper.refresh(None).unwrap(), 0);

    // An added address is asked for at once, and its login is not shown.
    let login = Login::Password {
        user: "me".into(),
        password: "s3cret".into(),
    };
    fake.answers.lock().unwrap().push_back(answer(200, TLE));
    keeper.add(club(Some(login))).unwrap();
    let own = |v: &[View]| v.iter().find(|f| f.own).unwrap().clone();
    let view = wait_for(&keeper, |v| own(v).standing.good.is_some());
    assert!(own(&view).login);
    let shown = serde_json::to_string(&view).unwrap();
    assert!(!shown.contains("s3cret") && !shown.contains("\"me\""));

    // A day later, with daily refresh on, by itself.
    NOW.store(T0 + DAY, Ordering::SeqCst);
    fake.answers
        .lock()
        .unwrap()
        .extend([answer(304, ""), answer(304, "")]);
    keeper.set_daily(true).unwrap();
    wait_for(&keeper, |v| {
        [&v[0], &own(v)]
            .iter()
            .all(|f| f.standing.good == Some(T0 + DAY))
    });
    assert_eq!(fake.asked.lock().unwrap().len(), 5);
}

static LATER: AtomicI64 = AtomicI64::new(T0);

#[test]
fn an_announcement_is_sent_once_now_or_not_at_all() {
    let dir = Dir::new("push");
    let fake = Fake::default();
    let keeper = Keeper::start(
        dir.store(),
        vec![],
        fake.clone(),
        Some(|| LATER.load(Ordering::SeqCst)),
    )
    .unwrap();
    let said = || -> Vec<String> {
        let said = fake.said.lock().unwrap();
        said.iter().map(|(_, text)| text.clone()).collect()
    };
    let until = |what: &dyn Fn(&Sent) -> bool| {
        let end = Instant::now() + Duration::from_secs(10);
        while !what(&keeper.push().1) {
            assert!(Instant::now() < end, "{:?}", keeper.push());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    assert_eq!(keeper.push(), (None, Sent::default()));
    assert!(keeper.say("up", false).unwrap_err().contains("set up"));
    let to = |url: &str| {
        Some(Push {
            url: url.into(),
            login: None,
        })
    };
    assert!(keeper.set_push(to("http://push.example.org/t")).is_err());
    keeper.set_push(to("https://push.example.org/t")).unwrap();
    assert_eq!(keeper.push().0.as_deref(), Some("push.example.org"));

    // Two pages say the same, and it is sent once. A test may repeat it.
    keeper.say("up", false).unwrap();
    keeper.say("up", false).unwrap();
    until(&|s| s.good == Some(T0));
    keeper.say("up", true).unwrap();
    keeper.say("set", false).unwrap();
    for bad in ["", " ", "a\nb", &"x".repeat(MAX_TEXT + 1)] {
        assert!(keeper.say(bad, false).is_err());
    }

    // What fails is told and not tried again.
    fake.takes.lock().unwrap().push_back(Ok(200));
    LATER.store(T0 + 1, Ordering::SeqCst);
    for (answer, why) in [
        (Ok(403), "does not accept the login"),
        (Ok(302), "error 302"),
        (Ok(429), "too much"),
        (
            Err(Failure {
                why: "cable".into(),
                reached: false,
            }),
            "No answer: cable",
        ),
    ] {
        // Everything before must be out, or it would take this answer.
        let end = Instant::now() + Duration::from_secs(10);
        while !fake.takes.lock().unwrap().is_empty() {
            keeper.say("next", true).unwrap();
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(5));
        }
        std::thread::sleep(Duration::from_millis(30));
        let before = said().len();
        fake.takes.lock().unwrap().push_back(answer);
        keeper.say(why, true).unwrap();
        until(&|s| s.error.as_ref().is_some_and(|e| e.contains(why)));
        assert_eq!(said().len(), before + 1);
    }

    // One that waited too long is no news any more.
    let before = said().len();
    let hold = fake.takes.lock().unwrap();
    keeper.say("first", true).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    keeper.say("late", true).unwrap();
    LATER.fetch_add(STALE + 1, Ordering::SeqCst);
    drop(hold);
    until(&|s| s.error.as_ref().is_some_and(|e| e.contains("too late")));
    assert_eq!(said()[before..], ["first"]);

    // The address is kept, and forgotten when it is taken away.
    let file = dir.0.join("downloads.json");
    assert!(std::fs::read_to_string(&file)
        .unwrap()
        .contains("push.example.org"));
    keeper.set_push(None).unwrap();
    assert_eq!(keeper.push(), (None, Sent::default()));
    assert!(!std::fs::read_to_string(&file)
        .unwrap()
        .contains("push.example.org"));
}

#[test]
fn offline_no_site_is_asked_and_the_choices_stay() {
    let dir = Dir::new("kept-offline");
    let fake = Fake::default();
    let keeper = Keeper::start(dir.store(), vec![], fake.clone(), Some(|| T0)).unwrap();
    let push = Push {
        url: "https://push.example.org/t".into(),
        login: None,
    };
    keeper.set_push(Some(push)).unwrap();
    keeper.set_offline(true).unwrap();
    // Everything that would ask a site by itself or on request.
    keeper.set_daily(true).unwrap();
    for refused in [
        keeper.refresh(None).map(drop),
        keeper.refresh(Some("celestrak")).map(drop),
        keeper.say("up", true),
    ] {
        assert!(refused.unwrap_err().contains("offline"));
    }
    keeper.add(club(None)).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    drop(keeper);
    let mut store = dir.store();
    assert_eq!((store.offline(), store.daily()), (true, true));
    assert!(store.push().is_some());
    assert!(store.due(T0).is_empty());
    assert!(store.begin("celestrak", T0).is_err());
    assert_eq!(store.standing("celestrak").tried, None);
    drop(store);
    assert!(fake.asked.lock().unwrap().is_empty());
    assert!(fake.said.lock().unwrap().is_empty());
    // Online again, the daily refresh goes on by itself.
    let keeper = Keeper::start(dir.store(), vec![], fake.clone(), Some(|| T0)).unwrap();
    keeper.set_offline(false).unwrap();
    wait_for(&keeper, |v| {
        v.iter()
            .filter(|f| f.on)
            .all(|f| f.standing.error.is_some())
    });
    assert_eq!(fake.asked.lock().unwrap().len(), 4);
}
