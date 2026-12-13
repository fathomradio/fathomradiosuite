// SPDX-License-Identifier: GPL-2.0-or-later

//! Keying the transmitter, and making sure it is let go.

use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, TryLockError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::rigctld::{Client, PttSource};

/// One way of keying the transmitter.
pub trait Ptt: Send {
    /// Key (`true`) or unkey the transmitter.
    ///
    /// # Errors
    ///
    /// If the radio could not be told.
    fn set(&mut self, on: bool) -> io::Result<()>;

    /// What this is, for messages.
    fn describe(&self) -> String;
}

/// No keying: the radio keys itself from the audio (VOX), or the
/// operator keys it.
pub struct NoPtt;

impl Ptt for NoPtt {
    fn set(&mut self, _on: bool) -> io::Result<()> {
        Ok(())
    }

    fn describe(&self) -> String {
        "no PTT (VOX)".to_string()
    }
}

/// Keying through rigctld.
pub struct RigctldPtt {
    client: Client,
    source: PttSource,
}

impl RigctldPtt {
    /// Key through the rigctld at `addr`.
    ///
    /// # Errors
    ///
    /// If rigctld does not answer.
    pub fn connect(addr: SocketAddr, source: PttSource) -> io::Result<Self> {
        let mut client = Client::connect(addr)?;
        // Make sure the radio answers before it is ever keyed.
        client.ptt()?;
        Ok(Self { client, source })
    }
}

impl Ptt for RigctldPtt {
    fn set(&mut self, on: bool) -> io::Result<()> {
        self.client.set_ptt(on, self.source)
    }

    fn describe(&self) -> String {
        format!("rigctld at {}", self.client.addr())
    }
}

/// A PTT for tests: it keys nothing and records what it was told.
#[derive(Clone, Default)]
pub struct FakePtt {
    log: Arc<Mutex<Vec<(bool, Instant)>>>,
    fail: Arc<AtomicBool>,
}

impl FakePtt {
    /// A fake that is not keyed.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Every change, in order: on or off, and when.
    #[must_use]
    pub fn log(&self) -> Vec<(bool, Instant)> {
        self.log.lock().expect("fake lock").clone()
    }

    /// Whether the last thing it was told was to key.
    #[must_use]
    pub fn is_keyed(&self) -> bool {
        self.log().last().is_some_and(|&(on, _)| on)
    }

    /// Make every later key fail, as a radio that does not answer.
    pub fn fail_keying(&self, fail: bool) {
        self.fail.store(fail, Ordering::SeqCst);
    }
}

impl Ptt for FakePtt {
    fn set(&mut self, on: bool) -> io::Result<()> {
        if on && self.fail.load(Ordering::SeqCst) {
            return Err(io::Error::other("the fake radio does not answer"));
        }
        self.log
            .lock()
            .expect("fake lock")
            .push((on, Instant::now()));
        Ok(())
    }

    fn describe(&self) -> String {
        "fake PTT".to_string()
    }
}

/// Times keying to let go is retried before giving up.
const RELEASE_TRIES: u32 = 3;

struct Watch {
    /// When the current key must end, if keyed.
    deadline: Option<Instant>,
    stop: bool,
}

struct Inner {
    ptt: Mutex<Box<dyn Ptt>>,
    keyed: AtomicBool,
    /// Counts keys, so a guard knows whether it still holds the key.
    generation: AtomicU64,
    /// Keys the watchdog ended.
    trips: AtomicU64,
    max_key: Duration,
    watch: Mutex<Watch>,
    wake: Condvar,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Inner {
    /// Unkey. Retries a few times; a radio that cannot be reached is
    /// reported.
    fn release(&self, ptt: &mut dyn Ptt) -> io::Result<()> {
        self.generation.fetch_add(1, Ordering::SeqCst);
        lock(&self.watch).deadline = None;
        let mut result = Ok(());
        for _ in 0..RELEASE_TRIES {
            result = ptt.set(false);
            if result.is_ok() {
                break;
            }
        }
        // Counted as released even on error: nothing more can be done
        // from here, and the next key tries again.
        self.keyed.store(false, Ordering::SeqCst);
        result
    }

    /// Unkey without waiting long for a thread that is keying, for panic
    /// and signal handlers.
    fn release_urgently(&self) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match self.ptt.try_lock() {
                Ok(mut ptt) => {
                    let _ = self.release(ptt.as_mut());
                    return;
                }
                Err(TryLockError::Poisoned(p)) => {
                    let _ = self.release(p.into_inner().as_mut());
                    return;
                }
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(TryLockError::WouldBlock) => return,
            }
        }
    }
}

/// Every switch, so [`release_all`] can reach them.
static SWITCHES: Mutex<Vec<Weak<Inner>>> = Mutex::new(Vec::new());

/// Unkey every transmitter this process keyed.
pub fn release_all() {
    let switches: Vec<Arc<Inner>> = lock(&SWITCHES).iter().filter_map(Weak::upgrade).collect();
    for s in switches {
        s.release_urgently();
    }
}

/// A [`Ptt`] with the safety rules: a watchdog that ends any key after
/// the longest time allowed on the air, release when a guard is dropped
/// or the switch goes away, and [`release_all`].
pub struct PttSwitch {
    inner: Arc<Inner>,
    watchdog: Option<JoinHandle<()>>,
}

/// Holds the transmitter keyed; unkeys when dropped.
#[must_use = "the transmitter is unkeyed when the guard is dropped"]
pub struct KeyGuard<'a> {
    switch: &'a PttSwitch,
    generation: u64,
}

impl PttSwitch {
    /// A switch over `ptt` that never stays keyed longer than `max_key`.
    /// The transmitter is unkeyed first, in case an earlier run left it
    /// keyed.
    ///
    /// # Errors
    ///
    /// If unkeying fails, or the watchdog thread cannot start.
    pub fn new(ptt: Box<dyn Ptt>, max_key: Duration) -> io::Result<Self> {
        let inner = Arc::new(Inner {
            ptt: Mutex::new(ptt),
            keyed: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            trips: AtomicU64::new(0),
            max_key,
            watch: Mutex::new(Watch {
                deadline: None,
                stop: false,
            }),
            wake: Condvar::new(),
        });
        {
            let mut ptt = lock(&inner.ptt);
            inner.release(ptt.as_mut())?;
        }
        let dog = Arc::clone(&inner);
        let watchdog = thread::Builder::new()
            .name("ptt-watchdog".to_string())
            .spawn(move || watchdog(&dog))?;
        let mut all = lock(&SWITCHES);
        all.retain(|w| w.strong_count() > 0);
        all.push(Arc::downgrade(&inner));
        Ok(Self {
            inner,
            watchdog: Some(watchdog),
        })
    }

    /// Key the transmitter until the guard is dropped, or the watchdog
    /// ends it.
    ///
    /// # Errors
    ///
    /// If the radio could not be keyed; it is unkeyed again in case the
    /// command half worked.
    pub fn key(&self) -> io::Result<KeyGuard<'_>> {
        let mut ptt = lock(&self.inner.ptt);
        let generation = self.inner.generation.fetch_add(1, Ordering::SeqCst) + 1;
        // Arm the watchdog first, so a key that hangs is still ended.
        lock(&self.inner.watch).deadline = Some(Instant::now() + self.inner.max_key);
        self.inner.wake.notify_all();
        self.inner.keyed.store(true, Ordering::SeqCst);
        if let Err(e) = ptt.set(true) {
            let _ = self.inner.release(ptt.as_mut());
            return Err(e);
        }
        Ok(KeyGuard {
            switch: self,
            generation,
        })
    }

    /// Unkey now.
    ///
    /// # Errors
    ///
    /// If the radio could not be told.
    pub fn release(&self) -> io::Result<()> {
        let mut ptt = lock(&self.inner.ptt);
        self.inner.release(ptt.as_mut())
    }

    /// Whether the transmitter is keyed.
    #[must_use]
    pub fn is_keyed(&self) -> bool {
        self.inner.keyed.load(Ordering::SeqCst)
    }

    /// Keys the watchdog has ended.
    #[must_use]
    pub fn watchdog_trips(&self) -> u64 {
        self.inner.trips.load(Ordering::SeqCst)
    }

    /// Longest time a key may last.
    #[must_use]
    pub fn max_key(&self) -> Duration {
        self.inner.max_key
    }

    /// What keys the radio.
    #[must_use]
    pub fn describe(&self) -> String {
        lock(&self.inner.ptt).describe()
    }
}

impl KeyGuard<'_> {
    /// Whether this key still holds: false once the watchdog, an
    /// emergency release or a later key ended it.
    #[must_use]
    pub fn holds(&self) -> bool {
        self.switch.inner.keyed.load(Ordering::SeqCst)
            && self.switch.inner.generation.load(Ordering::SeqCst) == self.generation
    }

    /// Unkey now, and report whether the radio was told.
    ///
    /// # Errors
    ///
    /// If the radio could not be told.
    pub fn release(self) -> io::Result<()> {
        let result = if self.holds() {
            self.switch.release()
        } else {
            Ok(())
        };
        std::mem::forget(self);
        result
    }
}

impl Drop for KeyGuard<'_> {
    fn drop(&mut self) {
        if self.holds() {
            let _ = self.switch.release();
        }
    }
}

impl Drop for PttSwitch {
    fn drop(&mut self) {
        let _ = self.release();
        lock(&self.inner.watch).stop = true;
        self.inner.wake.notify_all();
        if let Some(t) = self.watchdog.take() {
            let _ = t.join();
        }
    }
}

fn watchdog(inner: &Inner) {
    let mut watch = lock(&inner.watch);
    loop {
        if watch.stop {
            return;
        }
        match watch.deadline {
            None => {
                watch = inner
                    .wake
                    .wait(watch)
                    .unwrap_or_else(PoisonError::into_inner)
            }
            Some(at) => {
                let now = Instant::now();
                if now < at {
                    watch = inner
                        .wake
                        .wait_timeout(watch, at - now)
                        .unwrap_or_else(PoisonError::into_inner)
                        .0;
                    continue;
                }
                watch.deadline = None;
                drop(watch);
                inner.trips.fetch_add(1, Ordering::SeqCst);
                inner.release_urgently();
                watch = lock(&inner.watch);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rigctld::fake::FakeRigctld;

    /// [`release_all`] reaches every switch in the process, so tests
    /// that key take turns.
    static SERIAL: Mutex<()> = Mutex::new(());

    fn serial() -> MutexGuard<'static, ()> {
        lock(&SERIAL)
    }

    fn switch(max: Duration) -> (PttSwitch, FakePtt) {
        let fake = FakePtt::new();
        let s = PttSwitch::new(Box::new(fake.clone()), max).unwrap();
        (s, fake)
    }

    #[test]
    fn a_new_switch_unkeys_first() {
        let _serial = serial();
        let (_s, fake) = switch(Duration::from_secs(5));
        assert_eq!(fake.log().len(), 1);
        assert!(!fake.is_keyed());
    }

    #[test]
    fn dropping_the_guard_unkeys() {
        let _serial = serial();
        let (s, fake) = switch(Duration::from_secs(5));
        {
            let g = s.key().unwrap();
            assert!(g.holds());
            assert!(fake.is_keyed());
            assert!(s.is_keyed());
        }
        assert!(!fake.is_keyed());
        assert!(!s.is_keyed());
    }

    #[test]
    fn a_panic_while_keyed_unkeys() {
        let _serial = serial();
        let (s, fake) = switch(Duration::from_secs(5));
        let s = Arc::new(s);
        let s2 = Arc::clone(&s);
        let r = thread::spawn(move || {
            let _g = s2.key().unwrap();
            panic!("a fault while transmitting");
        })
        .join();
        assert!(r.is_err());
        assert!(!fake.is_keyed());
    }

    #[test]
    fn the_watchdog_ends_a_key_that_lasts_too_long() {
        let _serial = serial();
        let (s, fake) = switch(Duration::from_millis(100));
        let g = s.key().unwrap();
        thread::sleep(Duration::from_millis(400));
        assert!(!fake.is_keyed());
        assert!(!g.holds());
        assert_eq!(s.watchdog_trips(), 1);
        drop(g);
        // A later key works and is timed afresh.
        let g = s.key().unwrap();
        assert!(g.holds());
        assert!(g.release().is_ok());
        assert!(!fake.is_keyed());
        assert_eq!(s.watchdog_trips(), 1);
    }

    #[test]
    fn release_all_reaches_every_switch() {
        let _serial = serial();
        let (a, fa) = switch(Duration::from_secs(5));
        let (b, fb) = switch(Duration::from_secs(5));
        let ga = a.key().unwrap();
        let gb = b.key().unwrap();
        release_all();
        assert!(!fa.is_keyed() && !fb.is_keyed());
        assert!(!ga.holds() && !gb.holds());
    }

    #[test]
    fn a_failed_key_leaves_the_radio_unkeyed() {
        let _serial = serial();
        let (s, fake) = switch(Duration::from_secs(5));
        fake.fail_keying(true);
        assert!(s.key().is_err());
        assert!(!s.is_keyed());
        assert!(!fake.is_keyed());
    }

    #[test]
    fn dropping_the_switch_unkeys() {
        let _serial = serial();
        let (s, fake) = switch(Duration::from_secs(5));
        let g = s.key().unwrap();
        std::mem::forget(g);
        assert!(fake.is_keyed());
        drop(s);
        assert!(!fake.is_keyed());
    }

    #[test]
    fn keying_through_a_fake_rigctld() {
        let _serial = serial();
        let rig = FakeRigctld::start();
        let ptt = RigctldPtt::connect(rig.addr(), PttSource::Default).unwrap();
        let s = PttSwitch::new(Box::new(ptt), Duration::from_secs(5)).unwrap();
        assert!(s.describe().contains("rigctld"));
        let g = s.key().unwrap();
        assert!(rig.state().ptt);
        drop(g);
        assert!(!rig.state().ptt);
        assert_eq!(rig.state().commands, ["t", "T 0", "T 1", "T 0"]);
    }

    #[test]
    fn a_refused_key_through_rigctld_is_an_error() {
        let _serial = serial();
        let rig = FakeRigctld::start();
        let ptt = RigctldPtt::connect(rig.addr(), PttSource::Default).unwrap();
        let s = PttSwitch::new(Box::new(ptt), Duration::from_secs(5)).unwrap();
        rig.state().refuse_ptt = Some(-11);
        assert!(s.key().is_err());
        assert!(!s.is_keyed());
    }
}
