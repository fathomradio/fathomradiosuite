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
    /// The radio could not be told.
    fn set(&mut self, on: bool) -> io::Result<()>;

    /// What this is, for messages.
    fn describe(&self) -> String;

    /// Whether the transmitter is still keyed for this app, asked a few times
    /// a second while it should be. Answer from what is already known, within
    /// a few milliseconds. The default is for a radio nobody else unkeys.
    fn still_keyed(&mut self) -> bool {
        true
    }
}

/// No keying: the radio keys itself from the audio, or the operator keys it.
pub struct NoPtt;

impl Ptt for NoPtt {
    fn set(&mut self, _on: bool) -> io::Result<()> {
        Ok(())
    }

    fn describe(&self) -> String {
        "no PTT".to_string()
    }
}

/// Keying through rigctld. Constructing this arms transmit and probes with `t`.
pub struct RigctldPtt {
    client: Client,
    source: PttSource,
}

impl RigctldPtt {
    /// Key through the rigctld at `addr`.
    ///
    /// The client is armed for transmit. A passive session must not call this.
    ///
    /// # Errors
    ///
    /// rigctld does not answer, or the address is not loopback.
    pub fn connect(addr: SocketAddr, source: PttSource) -> io::Result<Self> {
        let mut client = Client::connect(addr)?;
        client.arm_transmit();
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

    /// Every change, in order.
    #[must_use]
    pub fn log(&self) -> Vec<(bool, Instant)> {
        self.log.lock().expect("fake lock").clone()
    }

    /// Whether the last command keyed the radio.
    #[must_use]
    pub fn is_keyed(&self) -> bool {
        self.log().last().is_some_and(|&(on, _)| on)
    }

    /// Make every later key fail.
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

const RELEASE_TRIES: u32 = 3;
/// How often a keyed transmitter is asked whether it still is.
const KEYED_CHECK: Duration = Duration::from_millis(100);
/// How often a transmitter that did not take its unkey is told again.
const UNKEY_AGAIN: Duration = Duration::from_secs(1);
/// How long that goes on after the switch is dropped.
const UNKEY_AFTER_DROP: Duration = Duration::from_secs(30);

struct Watch {
    deadline: Option<Instant>,
    /// When to unkey again, after a transmitter that was keyed did not take it.
    unkey: Option<Instant>,
    stop: bool,
}

struct Inner {
    ptt: Mutex<Box<dyn Ptt>>,
    keyed: AtomicBool,
    generation: AtomicU64,
    trips: AtomicU64,
    ended: AtomicU64,
    max_key: Duration,
    watch: Mutex<Watch>,
    wake: Condvar,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Inner {
    fn release(&self, ptt: &mut dyn Ptt) -> io::Result<()> {
        self.generation.fetch_add(1, Ordering::SeqCst);
        let pending = {
            let mut watch = lock(&self.watch);
            watch.deadline = None;
            watch.unkey.take().is_some()
        };
        let mut result = Ok(());
        for _ in 0..RELEASE_TRIES {
            result = ptt.set(false);
            if result.is_ok() {
                break;
            }
        }
        let keyed = self.keyed.swap(false, Ordering::SeqCst);
        if result.is_err() && (keyed || pending) {
            lock(&self.watch).unkey = Some(Instant::now() + UNKEY_AGAIN);
            self.wake.notify_all();
        }
        result
    }

    /// Unkey a transmitter that did not take it before, unless it has been
    /// keyed anew or unkeyed since.
    fn unkey_again(&self) {
        let mut ptt = lock(&self.ptt);
        if lock(&self.watch).unkey.is_some() {
            let _ = self.release(ptt.as_mut());
        }
    }

    /// Notice a key that something else ended. A busy transmitter is asked
    /// next time.
    fn check_keyed(&self) {
        let mut ptt = match self.ptt.try_lock() {
            Ok(ptt) => ptt,
            Err(TryLockError::Poisoned(p)) => p.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        if self.keyed.load(Ordering::SeqCst) && !ptt.still_keyed() {
            self.ended.fetch_add(1, Ordering::SeqCst);
            let _ = self.release(ptt.as_mut());
        }
    }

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

static SWITCHES: Mutex<Vec<Weak<Inner>>> = Mutex::new(Vec::new());

/// Unkey every transmitter this process keyed.
pub fn release_all() {
    let switches: Vec<Arc<Inner>> = lock(&SWITCHES).iter().filter_map(Weak::upgrade).collect();
    for switch in switches {
        switch.release_urgently();
    }
}

/// Whether a transmitter of this process is keyed.
#[cfg(any(unix, windows))]
pub(crate) fn any_keyed() -> bool {
    lock(&SWITCHES)
        .iter()
        .filter_map(Weak::upgrade)
        .any(|switch| switch.keyed.load(Ordering::SeqCst))
}

/// A [`Ptt`] with a watchdog, release on drop, and [`release_all`].
///
/// A keyed transmitter that cannot be told to unkey, because its connection
/// is gone, is told again every second until it takes it or is keyed anew.
/// After the switch is dropped that goes on for half a minute.
pub struct PttSwitch {
    inner: Arc<Inner>,
    watchdog: Option<JoinHandle<()>>,
}

/// Holds the transmitter keyed. Dropping it unkeys.
#[must_use = "the transmitter is unkeyed when the guard is dropped"]
pub struct KeyGuard<'a> {
    switch: &'a PttSwitch,
    generation: u64,
}

impl PttSwitch {
    /// A switch over `ptt` that never stays keyed longer than `max_key`.
    /// The transmitter is unkeyed first.
    ///
    /// # Errors
    ///
    /// Unkeying failed, or the watchdog thread could not start.
    pub fn new(ptt: Box<dyn Ptt>, max_key: Duration) -> io::Result<Self> {
        let inner = Arc::new(Inner {
            ptt: Mutex::new(ptt),
            keyed: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            trips: AtomicU64::new(0),
            ended: AtomicU64::new(0),
            max_key,
            watch: Mutex::new(Watch {
                deadline: None,
                unkey: None,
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

    /// Key until the guard is dropped or the watchdog ends the key.
    ///
    /// # Errors
    ///
    /// The radio could not be keyed. It is unkeyed again in case the command half worked.
    pub fn key(&self) -> io::Result<KeyGuard<'_>> {
        let mut ptt = lock(&self.inner.ptt);
        let generation = self.inner.generation.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let mut watch = lock(&self.inner.watch);
            watch.deadline = Some(Instant::now() + self.inner.max_key);
            watch.unkey = None;
        }
        self.inner.wake.notify_all();
        self.inner.keyed.store(true, Ordering::SeqCst);
        if let Err(err) = ptt.set(true) {
            let _ = self.inner.release(ptt.as_mut());
            return Err(err);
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
    /// The radio could not be told.
    pub fn release(&self) -> io::Result<()> {
        let mut ptt = lock(&self.inner.ptt);
        self.inner.release(ptt.as_mut())
    }

    /// Whether the transmitter is keyed.
    #[must_use]
    pub fn is_keyed(&self) -> bool {
        self.inner.keyed.load(Ordering::SeqCst)
    }

    /// Whether the transmitter has not taken its last unkey, so that it may
    /// still transmit.
    #[must_use]
    pub fn unkey_pending(&self) -> bool {
        lock(&self.inner.watch).unkey.is_some()
    }

    /// Keys the watchdog has ended.
    #[must_use]
    pub fn watchdog_trips(&self) -> u64 {
        self.inner.trips.load(Ordering::SeqCst)
    }

    /// Keys something else ended first, such as the station.
    /// [`is_keyed`](Self::is_keyed) turns false within about 100 ms of one.
    #[must_use]
    pub fn ended_by_others(&self) -> u64 {
        self.inner.ended.load(Ordering::SeqCst)
    }

    /// What keys the radio.
    #[must_use]
    pub fn describe(&self) -> String {
        lock(&self.inner.ptt).describe()
    }

    /// Longest a single key may last before the watchdog unkeys.
    #[must_use]
    pub fn max_key(&self) -> Duration {
        self.inner.max_key
    }
}

impl KeyGuard<'_> {
    /// Whether this guard still holds the key.
    #[must_use]
    pub fn holds(&self) -> bool {
        self.switch.inner.keyed.load(Ordering::SeqCst)
            && self.switch.inner.generation.load(Ordering::SeqCst) == self.generation
    }

    /// Unkey now.
    ///
    /// # Errors
    ///
    /// The radio could not be told.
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
        let pending = {
            let mut watch = lock(&self.inner.watch);
            watch.stop = true;
            watch.unkey.is_some()
        };
        self.inner.wake.notify_all();
        // The thread goes on by itself while the transmitter may be keyed.
        if let Some(thread) = self.watchdog.take().filter(|_| !pending) {
            let _ = thread.join();
        }
    }
}

fn watchdog(inner: &Inner) {
    let mut watch = lock(&inner.watch);
    let mut dropped = None;
    loop {
        if watch.stop {
            let since = *dropped.get_or_insert_with(Instant::now);
            if watch.unkey.is_none() || since.elapsed() > UNKEY_AFTER_DROP {
                return;
            }
        }
        if let Some(at) = watch.unkey {
            let now = Instant::now();
            if now < at {
                watch = inner
                    .wake
                    .wait_timeout(watch, at - now)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            } else {
                // Keying takes the transmitter's lock before this one.
                drop(watch);
                inner.unkey_again();
                watch = lock(&inner.watch);
            }
            continue;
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
                    let (held, wait) = inner
                        .wake
                        .wait_timeout(watch, KEYED_CHECK.min(at - now))
                        .unwrap_or_else(PoisonError::into_inner);
                    watch = held;
                    if wait.timed_out() && !watch.stop {
                        // Keying takes the transmitter's lock before this one.
                        drop(watch);
                        inner.check_keyed();
                        watch = lock(&inner.watch);
                    }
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

    static SERIAL: Mutex<()> = Mutex::new(());

    fn serial() -> MutexGuard<'static, ()> {
        lock(&SERIAL)
    }

    fn switch(max: Duration) -> (PttSwitch, FakePtt) {
        let fake = FakePtt::new();
        let switched = PttSwitch::new(Box::new(fake.clone()), max).unwrap();
        (switched, fake)
    }

    #[test]
    fn a_new_switch_unkeys_first() {
        let _serial = serial();
        let (_switch, fake) = switch(Duration::from_secs(5));
        assert_eq!(fake.log().len(), 1);
        assert!(!fake.is_keyed());
    }

    #[test]
    fn a_key_ended_elsewhere_is_noticed_and_the_next_one_works() {
        struct Shared(FakePtt, Arc<AtomicBool>);
        impl Ptt for Shared {
            fn set(&mut self, on: bool) -> io::Result<()> {
                self.0.set(on)
            }
            fn describe(&self) -> String {
                "shared".into()
            }
            fn still_keyed(&mut self) -> bool {
                !self.1.load(Ordering::SeqCst)
            }
        }
        let _serial = serial();
        let (fake, ended) = (FakePtt::new(), Arc::new(AtomicBool::new(false)));
        let shared = Shared(fake.clone(), Arc::clone(&ended));
        let switched = PttSwitch::new(Box::new(shared), Duration::from_secs(20)).unwrap();
        let guard = switched.key().unwrap();
        thread::sleep(KEYED_CHECK * 3);
        assert!(guard.holds());
        ended.store(true, Ordering::SeqCst);
        let since = Instant::now();
        while guard.holds() {
            assert!(since.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!fake.is_keyed());
        assert_eq!(
            (switched.ended_by_others(), switched.watchdog_trips()),
            (1, 0)
        );
        drop(guard);

        ended.store(false, Ordering::SeqCst);
        let guard = switched.key().unwrap();
        thread::sleep(KEYED_CHECK * 3);
        assert!(guard.holds());
        assert_eq!(switched.ended_by_others(), 1);
    }

    #[test]
    fn dropping_the_guard_unkeys() {
        let _serial = serial();
        let (switched, fake) = switch(Duration::from_secs(5));
        {
            let guard = switched.key().unwrap();
            assert!(guard.holds());
            assert!(fake.is_keyed());
        }
        assert!(!fake.is_keyed());
        assert!(!switched.is_keyed());
    }

    #[test]
    fn a_panic_while_keyed_unkeys() {
        let _serial = serial();
        let (switched, fake) = switch(Duration::from_secs(5));
        let switched = Arc::new(switched);
        let other = Arc::clone(&switched);
        let result = thread::spawn(move || {
            let _guard = other.key().unwrap();
            panic!("a fault while transmitting");
        })
        .join();
        assert!(result.is_err());
        assert!(!fake.is_keyed());
    }

    #[test]
    fn the_watchdog_ends_a_key_that_lasts_too_long() {
        let _serial = serial();
        let (switched, fake) = switch(Duration::from_millis(80));
        let guard = switched.key().unwrap();
        thread::sleep(Duration::from_millis(400));
        assert!(!fake.is_keyed());
        assert!(!guard.holds());
        assert_eq!(switched.watchdog_trips(), 1);
        drop(guard);
        let guard = switched.key().unwrap();
        assert!(guard.holds());
        assert!(guard.release().is_ok());
        assert_eq!(switched.watchdog_trips(), 1);
    }

    #[test]
    fn a_radio_that_did_not_take_its_unkey_is_told_again() {
        struct Gone(FakePtt, Arc<AtomicBool>);
        impl Ptt for Gone {
            fn set(&mut self, on: bool) -> io::Result<()> {
                if self.1.load(Ordering::SeqCst) {
                    return Err(io::Error::other("no cable"));
                }
                self.0.set(on)
            }
            fn describe(&self) -> String {
                "gone".into()
            }
        }
        let comes_back = |fake: &FakePtt, gone: &AtomicBool| {
            assert!(fake.is_keyed());
            gone.store(false, Ordering::SeqCst);
            let since = Instant::now();
            while fake.is_keyed() {
                assert!(since.elapsed() < Duration::from_secs(5));
                thread::sleep(Duration::from_millis(10));
            }
        };
        let _serial = serial();
        let (fake, gone) = (FakePtt::new(), Arc::new(AtomicBool::new(false)));
        let ptt = Gone(fake.clone(), Arc::clone(&gone));
        let switched = PttSwitch::new(Box::new(ptt), Duration::from_secs(20)).unwrap();

        let guard = switched.key().unwrap();
        gone.store(true, Ordering::SeqCst);
        assert!(guard.release().is_err());
        assert!(switched.unkey_pending());
        comes_back(&fake, &gone);
        let told = fake.log().len();
        thread::sleep(UNKEY_AGAIN + KEYED_CHECK);
        assert!(!switched.unkey_pending());
        assert_eq!(fake.log().len(), told);

        // The same when nobody holds the switch any more.
        std::mem::forget(switched.key().unwrap());
        gone.store(true, Ordering::SeqCst);
        drop(switched);
        comes_back(&fake, &gone);
    }

    #[test]
    fn release_all_reaches_every_switch() {
        let _serial = serial();
        let (first, first_fake) = switch(Duration::from_secs(5));
        let (second, second_fake) = switch(Duration::from_secs(5));
        let first_guard = first.key().unwrap();
        let second_guard = second.key().unwrap();
        release_all();
        assert!(!first_fake.is_keyed() && !second_fake.is_keyed());
        assert!(!first_guard.holds() && !second_guard.holds());
    }

    #[test]
    fn a_failed_key_leaves_the_radio_unkeyed() {
        let _serial = serial();
        let (switched, fake) = switch(Duration::from_secs(5));
        fake.fail_keying(true);
        assert!(switched.key().is_err());
        assert!(!switched.is_keyed());
        assert!(!fake.is_keyed());
    }

    #[test]
    fn keying_through_a_fake_rigctld() {
        let _serial = serial();
        let rig = FakeRigctld::start();
        let ptt = RigctldPtt::connect(rig.addr(), PttSource::Default).unwrap();
        let switched = PttSwitch::new(Box::new(ptt), Duration::from_secs(5)).unwrap();
        assert!(switched.describe().contains("rigctld"));
        let guard = switched.key().unwrap();
        assert!(rig.state().ptt);
        drop(guard);
        assert!(!rig.state().ptt);
        assert_eq!(rig.state().commands, ["t", "T 0", "T 1", "T 0"]);
    }

    #[test]
    fn the_switch_reports_its_longest_key() {
        let _serial = serial();
        let (switched, _fake) = switch(Duration::from_millis(1500));
        assert_eq!(switched.max_key(), Duration::from_millis(1500));
    }

    #[test]
    fn a_refused_key_through_rigctld_is_an_error() {
        let _serial = serial();
        let rig = FakeRigctld::start();
        let ptt = RigctldPtt::connect(rig.addr(), PttSource::Default).unwrap();
        let switched = PttSwitch::new(Box::new(ptt), Duration::from_secs(5)).unwrap();
        rig.state().refuse_ptt = Some(-11);
        assert!(switched.key().is_err());
        assert!(!switched.is_keyed());
    }

    #[test]
    fn dropping_the_switch_unkeys() {
        let _serial = serial();
        let (switched, fake) = switch(Duration::from_secs(5));
        let guard = switched.key().unwrap();
        std::mem::forget(guard);
        assert!(fake.is_keyed());
        drop(switched);
        assert!(!fake.is_keyed());
    }
}
