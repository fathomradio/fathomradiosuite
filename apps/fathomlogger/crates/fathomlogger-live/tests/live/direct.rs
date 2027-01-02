//! Laptops that exchange with every other one, without a coordinator.

use super::*;
use fathomlogger_live::{Mesh, MeshSetup};

/// One laptop: its log, its folder, and what runs.
struct Laptop {
    name: &'static str,
    log: Arc<Book>,
    dir: PathBuf,
    /// Where to listen. Another port each time, unless it is set.
    at: SocketAddr,
    mesh: Option<Mesh>,
}

impl Laptop {
    fn new(dir: &Dir, name: &'static str) -> Self {
        Self {
            name,
            log: Book::open(&dir.at(&format!("{name}.sqlite"))),
            dir: dir.at(name),
            at: free(),
            mesh: None,
        }
    }

    /// Start, each time at another port, as after a change of network.
    fn try_on(&mut self, activation: Option<[u8; 32]>) -> Result<(), String> {
        self.mesh = None;
        let setup = MeshSetup {
            listen: self.at,
            name: self.name.into(),
            activation,
            since: since(),
            dir: self.dir.clone(),
        };
        self.mesh = Some(Mesh::start(setup, Arc::clone(&self.log) as _)?);
        Ok(())
    }

    fn begin(mut self) -> Self {
        self.try_on(Some(KEY)).unwrap();
        self
    }

    fn off(&mut self) {
        self.mesh = None;
    }

    fn mesh(&self) -> &Mesh {
        self.mesh.as_ref().unwrap()
    }

    fn view(&self) -> View {
        self.mesh().view()
    }

    /// Send a code of `other`, and start. Nothing is accepted yet.
    fn ask(&mut self, other: &Self) {
        let at = other.mesh().addr().unwrap();
        let print = look(at).unwrap();
        assert_eq!(other.view().fingerprint.as_ref(), Some(&print));
        other.mesh().invite(true).unwrap();
        let code = other.view().invitation.unwrap().code;
        Mesh::join(&self.dir, at, &print, &code, self.name).unwrap();
        self.try_on(None).unwrap();
        assert_eq!(self.view().state, State::Waiting);
    }

    fn accept(&self, name: &str) {
        let asking = self.view().asking;
        let one = asking.iter().find(|a| a.name == name).unwrap();
        assert!(self.mesh().decide(&one.id, true));
    }

    fn join(&mut self, other: &Self) {
        self.ask(other);
        other.accept(self.name);
        until("in", || (self.view().state == State::Open).then_some(()));
    }

    fn id_of(&self, name: &str) -> String {
        let all = self.view().computers;
        all.into_iter().find(|c| c.name == name).unwrap().id
    }
}

/// Every one of `all` knows the others and has seen that they hold the same.
fn verified(all: &[&Laptop], shared: usize) {
    for one in all {
        until(&format!("{} verified with {shared}", one.name), || {
            all.iter().for_each(|l| l.mesh().nudge());
            let v = one.view();
            let same = v.verified && v.shared == shared && v.only_here == 0;
            (same && v.computers.len() == all.len() - 1).then_some(())
        });
    }
}

#[test]
fn one_yes_lets_a_laptop_in_everywhere_and_any_of_them_may_be_off() {
    let dir = Dir::new("mesh");
    let mut a = Laptop::new(&dir, "Tent A").begin();
    let (mut b, mut c) = (Laptop::new(&dir, "Tent B"), Laptop::new(&dir, "Tent C"));
    for (n, laptop) in [&a, &b, &c].into_iter().enumerate() {
        laptop.log.log(n);
    }
    assert!(!a.view().verified, "alone");
    b.join(&a);
    // B's operator accepts C. Nobody asks A.
    c.join(&b);
    verified(&[&a, &b, &c], 3);
    assert_eq!(a.log.notes(), c.log.notes());
    let key = std::fs::read(c.mesh().key_file().unwrap()).unwrap();
    assert_eq!(key, KEY);

    // A summit goes to one operator only.
    a.mesh().pass(&a.id_of("Tent C"), summit()).unwrap();
    let passed = until("the summit", || {
        c.mesh().nudge();
        c.view().passed.pop()
    });
    assert_eq!((&*passed.from, passed.spot), ("Tent A", summit()));
    c.mesh().put_away(&passed.id);
    c.mesh().nudge();
    assert!(b.view().passed.is_empty() && c.view().passed.is_empty());

    // They agree about who counts, so nobody sends a number twice.
    let all = [&a, &b, &c];
    let next = |laptop: &Laptop, least| {
        let numbers = laptop.mesh().numbers().unwrap();
        numbers.next("CQ-WPX-CW 20M", least).unwrap()
    };
    let given: Vec<u32> = (0..9).map(|n| next(all[n % 3], 1)).collect();
    assert_eq!(given, (1..10).collect::<Vec<_>>());

    // The one that began it is off. The others go on, and it catches up at
    // another address, which they are told by itself.
    a.off();
    b.log.log(10);
    c.log.log(11);
    until("without A", || {
        b.mesh().nudge();
        (b.log.notes() == c.log.notes() && b.log.notes().len() == 5).then_some(())
    });
    assert!(!b.view().verified || b.view().computers[0].heard < Some(15));
    a.try_on(Some(KEY)).unwrap();
    verified(&[&a, &b, &c], 5);

    // A contact reaches a laptop that was never on together with its author.
    c.off();
    a.log.log(20);
    until("on B", || {
        a.mesh().nudge();
        (b.log.notes().len() == 6).then_some(())
    });
    a.off();
    c.try_on(None).unwrap();
    until("on C", || (c.log.notes().len() == 6).then_some(()));
    a.try_on(Some(KEY)).unwrap();
    verified(&[&a, &b, &c], 6);

    // Three versions of one contact: a choice on one settles it on all.
    a.off();
    b.off();
    c.off();
    for (laptop, text) in [(&a, "by A"), (&b, "by B"), (&c, "by C")] {
        laptop.log.note(laptop.log.row("contact 000"), text);
    }
    a.try_on(Some(KEY)).unwrap();
    b.try_on(None).unwrap();
    // Both have moved, and neither knows where the other is now.
    let known = a.id_of("Tent B");
    b.join(&a);
    assert_eq!(a.id_of("Tent B"), known, "still the same laptop");
    c.join(&b);
    let review = until("three versions", || {
        c.mesh().nudge();
        let review = c.log.with(|db| db.field_review(&KEY).unwrap());
        let conflict = review.conflicts.into_iter().next()?;
        (conflict.choices.len() == 3).then_some(conflict)
    });
    let kept = review
        .choices
        .iter()
        .find(|c| c.qso.comment.as_deref() == Some("by B"))
        .unwrap()
        .version;
    c.log
        .with(|db| db.resolve_field(&KEY, &review.event, &kept).unwrap());
    verified(&[&a, &b, &c], 6);
    for laptop in [&a, &b, &c] {
        assert!(laptop.log.notes().contains(&"by B".into()));
    }
}

#[test]
fn one_no_takes_a_laptop_out_everywhere_and_a_new_code_lets_it_back() {
    let dir = Dir::new("mesh-out");
    let a = Laptop::new(&dir, "Tent A").begin();
    let (mut b, mut c) = (Laptop::new(&dir, "Tent B"), Laptop::new(&dir, "Tent C"));
    b.join(&a);
    c.join(&b);
    a.log.log(1);
    verified(&[&a, &b, &c], 1);

    // A never let C in, and takes it out for B as well.
    let old = a.id_of("Tent C");
    assert!(a.mesh().remove(&old) && !a.mesh().remove(&old));
    until("C knows", || {
        c.mesh().nudge();
        (c.view().state == State::Removed).then_some(())
    });
    until("B knows", || {
        b.mesh().nudge();
        (b.view().computers.len() == 1).then_some(())
    });
    assert!(!c.view().verified);
    a.log.log(2);
    c.log.log(3);
    verified(&[&a, &b], 2);
    // Starting again does not help.
    c.try_on(None).unwrap();
    assert_eq!(c.view().state, State::Removed);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!((c.log.notes().len(), b.log.notes().len()), (2, 2));

    c.join(&b);
    verified(&[&a, &b, &c], 3);
    assert_ne!(a.id_of("Tent C"), old);

    // Leaving tells the others, and forgets the way back.
    c.mesh.take().unwrap().leave().unwrap();
    verified(&[&a, &b], 3);
    assert!(c.try_on(None).unwrap_err().contains("not joined"));
    assert_eq!(c.log.notes().len(), 3, "the contacts stay");
}

#[test]
fn a_laptop_that_is_out_cannot_talk_another_one_out() {
    let dir = Dir::new("mesh-talk");
    let mut a = Laptop::new(&dir, "Tent A").begin();
    let (mut b, mut c) = (Laptop::new(&dir, "Tent B"), Laptop::new(&dir, "Tent C"));
    b.join(&a);
    c.join(&b);
    verified(&[&a, &b, &c], 0);
    c.at = c.mesh().addr().unwrap();
    a.off();
    assert!(c.mesh().remove(&c.id_of("Tent B")));
    until("B knows", || {
        b.mesh().nudge();
        (b.view().state == State::Removed).then_some(())
    });
    // A comes back, and only B is there to be called.
    c.off();
    a.try_on(Some(KEY)).unwrap();
    for _ in 0..20 {
        a.mesh().nudge();
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(a.view().state, State::Open);
    }
    c.try_on(None).unwrap();
    verified(&[&a, &c], 0);
}

#[test]
fn nothing_is_told_before_the_yes_and_a_code_brings_in_one_laptop() {
    let dir = Dir::new("mesh-door");
    let mut a = Laptop::new(&dir, "Tent A").begin();
    a.log.log(1);
    let mut b = Laptop::new(&dir, "Tent B");
    b.ask(&a);
    // Restarted while it waits.
    b.try_on(None).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(b.view().state, State::Waiting);
    assert!(b.mesh().addr().is_none() && b.mesh().key_file().is_none());
    assert!(b.mesh().invite(true).is_err());
    assert!(a.view().computers.is_empty() && b.log.notes().is_empty());
    let id = a.view().asking[0].id.clone();
    assert!(a.mesh().decide(&id, false));
    until("refused", || {
        b.mesh().nudge();
        (b.view().state == State::Removed).then_some(())
    });

    // The other way in is refused before the code is used up.
    let at = a.mesh().addr().unwrap();
    let print = look(at).unwrap();
    a.mesh().invite(true).unwrap();
    let code = a.view().invitation.unwrap().code;
    let wrong = join(&b.dir, at, &print, &code, "Tent B").unwrap_err();
    assert!(wrong.contains("no coordinator"), "{wrong}");
    assert_eq!(a.view().invitation.unwrap().code, code);

    // The key that a code gives can only introduce one laptop.
    let ask = |code: &str| serde_json::json!({"protocol": 1, "code": code, "name": "Tent X", "direct": true});
    let mut raw = Client::new(at, &print);
    let given: serde_json::Value = raw.post("/join", &ask(&code)).unwrap();
    raw.set_key("fathom-log", given["key"].as_str().unwrap());
    let none = serde_json::json!({"held": {}});
    let status = |raw: &mut Client, path: &str, body: &serde_json::Value| match raw
        .post::<serde_json::Value>(path, body)
    {
        Err(Failure::Refused { status, .. }) => status,
        other => panic!("{path}: {other:?}"),
    };
    let empty = serde_json::json!({"laptops": {}, "out": []});
    let say = |id: &str| serde_json::json!({"protocol": 1, "id": id, "roster": empty});
    assert_eq!(status(&mut raw, "/meet", &say("one")), 403, "not accepted");
    a.accept("Tent X");
    assert_eq!(status(&mut raw, "/compare", &none), 401);
    assert_eq!(status(&mut raw, "/take", &none), 401);
    raw.post::<serde_json::Value>("/meet", &say("one")).unwrap();
    assert_eq!(status(&mut raw, "/meet", &say("two")), 410);
    assert_eq!(status(&mut raw, "/compare", &none), 401);
    assert!(a.view().computers.is_empty());

    // And not after a restart.
    a.try_on(Some(KEY)).unwrap();
    let at = a.mesh().addr().unwrap();
    let mut again = Client::new(at, &print);
    again.set_key("fathom-log", given["key"].as_str().unwrap());
    assert_eq!(status(&mut again, "/meet", &say("one")), 401);

    // Nor does a laptop get into a coordinator's log directly.
    let lead = host(&dir, &a.log, free());
    lead.invite(true).unwrap();
    let code = lead.view().invitation.unwrap().code;
    let print = look(lead.addr()).unwrap();
    let wrong = Mesh::join(&b.dir, lead.addr(), &print, &code, "Tent B").unwrap_err();
    assert!(wrong.contains("has a coordinator"), "{wrong}");
    let refused = MeshSetup {
        listen: "0.0.0.0:7330".parse().unwrap(),
        name: "Tent".into(),
        activation: Some(KEY),
        since: since(),
        dir: b.dir.clone(),
    };
    assert!(Mesh::start(refused, Arc::clone(&b.log) as _).is_err());
}
