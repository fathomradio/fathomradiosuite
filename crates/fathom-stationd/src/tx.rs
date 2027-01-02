// SPDX-License-Identifier: GPL-2.0-or-later

//! Holds the RAII key guard on a thread that owns the [`PttSwitch`].
//!
//! The guard stays on that thread for the whole key. Unkey, disconnect, and
//! drop set a flag and join, which drops the guard. The watchdog inside
//! [`PttSwitch`](fathom_rig::ptt::PttSwitch) unkeys on its own if this thread
//! is late. Callers read [`KeyView`] and do not touch the switch.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use fathom_rig::ptt::{Ptt, PttSwitch};

/// Shared view of the key. The PTT thread writes it. Callers only load it.
#[derive(Clone, Debug)]
pub struct KeyView {
    keyed: Arc<AtomicBool>,
    trips: Arc<AtomicU64>,
}

impl KeyView {
    pub(crate) fn detached() -> Self {
        Self::new()
    }

    fn new() -> Self {
        Self {
            keyed: Arc::new(AtomicBool::new(false)),
            trips: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Whether the transmitter is keyed, or did not take its unkey and may
    /// still be.
    #[must_use]
    pub fn is_keyed(&self) -> bool {
        self.keyed.load(Ordering::SeqCst)
    }

    /// Keys the watchdog has ended.
    #[must_use]
    pub fn trips(&self) -> u64 {
        self.trips.load(Ordering::SeqCst)
    }
}

enum Cmd {
    Key {
        trips: u64,
        reply: Sender<io::Result<()>>,
    },
    Unkey(Sender<()>),
    /// A radio that was missing is there now.
    Opened,
    Stop,
}

struct Live {
    flag: Arc<AtomicBool>,
    back: Receiver<PttSwitch>,
    handle: JoinHandle<()>,
}

/// The transmit switch.
pub struct Tx {
    commands: Sender<Cmd>,
    join: Option<JoinHandle<()>>,
    view: KeyView,
}

impl Tx {
    /// Unkey `ptt` immediately, then serve key and unkey commands.
    ///
    /// # Errors
    ///
    /// The radio refused the opening unkey, or the thread did not start.
    pub fn start(ptt: Box<dyn Ptt>, max_key: Duration) -> io::Result<Self> {
        let switch = PttSwitch::new(ptt, max_key)?;
        let (commands, rx) = mpsc::channel();
        let view = KeyView::new();
        let keyed = Arc::clone(&view.keyed);
        let trips = Arc::clone(&view.trips);
        let join = thread::Builder::new()
            .name("ptt-key".into())
            .spawn(move || owner(switch, rx, keyed, trips))?;
        Ok(Self {
            commands,
            join: Some(join),
            view,
        })
    }

    /// The atomics the server and the tests read.
    #[must_use]
    pub fn view(&self) -> KeyView {
        self.view.clone()
    }

    /// Key until [`unkey`](Self::unkey), drop, or the watchdog.
    ///
    /// `trips` is how often the watchdog had ended a key when this sender got
    /// its turn. If it has done so since, the turn is over and nothing is
    /// keyed: an order that repeats, as from a key that sticks, can arrive
    /// before the server has seen the trip.
    ///
    /// # Errors
    ///
    /// The watchdog has ended a key since, the radio did not key, or the PTT
    /// thread has stopped.
    pub fn key(&self, trips: u64) -> io::Result<()> {
        let (tx, rx) = mpsc::channel();
        self.commands
            .send(Cmd::Key { trips, reply: tx })
            .map_err(|_| io::Error::other("PTT stopped"))?;
        match rx.recv_timeout(Duration::from_secs(2)) {
            Ok(result) => result,
            Err(_) => {
                // It may still key after this answer.
                self.release();
                Err(io::Error::other("key timed out"))
            }
        }
    }

    /// Ask the PTT thread to drop the guard, without waiting for it.
    pub fn release(&self) {
        let (tx, _rx) = mpsc::channel();
        let _ = self.commands.send(Cmd::Unkey(tx));
    }

    /// The radio turned up after the start: unkey it, as
    /// [`start`](Self::start) does, without waiting for it.
    pub fn opened(&self) {
        let _ = self.commands.send(Cmd::Opened);
    }

    /// Drop the guard. The transmitter is unkeyed when this returns.
    pub fn unkey(&self) {
        let (tx, rx) = mpsc::channel();
        if self.commands.send(Cmd::Unkey(tx)).is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(2));
        }
    }
}

impl Drop for Tx {
    fn drop(&mut self) {
        let _ = self.commands.send(Cmd::Stop);
        if let Some(handle) = self.join.take() {
            let _ = handle.join();
        }
    }
}

fn owner(switch: PttSwitch, rx: Receiver<Cmd>, keyed: Arc<AtomicBool>, trips: Arc<AtomicU64>) {
    let mut held = Some(switch);
    let mut live: Option<Live> = None;
    loop {
        let cmd = rx.recv_timeout(Duration::from_millis(10));
        reclaim(&mut held, &mut live, &keyed, &trips);
        match cmd {
            Ok(Cmd::Key {
                trips: at_grant,
                reply,
            }) => {
                if live.is_some() {
                    let _ = reply.send(Ok(()));
                    continue;
                }
                let Some(switch) = held.take() else {
                    let _ = reply.send(Err(io::Error::other("PTT is not ready")));
                    continue;
                };
                // Asked of the switch itself, on the only thread that keys.
                if switch.watchdog_trips() != at_grant {
                    held = Some(switch);
                    let _ = reply.send(Err(io::Error::other(
                        "the time limit ended this transmission",
                    )));
                    continue;
                }
                match spawn_key(switch, &keyed, &trips) {
                    Ok((job, started)) => match started.recv_timeout(Duration::from_secs(2)) {
                        Ok(Ok(())) => {
                            live = Some(job);
                            let _ = reply.send(Ok(()));
                        }
                        Ok(Err(err)) => {
                            live = Some(job);
                            stop_live(&mut held, &mut live, &keyed, &trips);
                            let _ = reply.send(Err(err));
                        }
                        Err(_) => {
                            live = Some(job);
                            stop_live(&mut held, &mut live, &keyed, &trips);
                            let _ = reply.send(Err(io::Error::other("key timed out")));
                        }
                    },
                    Err(err) => {
                        let _ = reply.send(Err(err));
                    }
                }
            }
            Ok(Cmd::Unkey(reply)) => {
                stop_live(&mut held, &mut live, &keyed, &trips);
                keyed.store(false, Ordering::SeqCst);
                let _ = reply.send(());
            }
            Ok(Cmd::Opened) => {
                if let Some(switch) = held.as_ref() {
                    let _ = switch.release();
                }
            }
            Ok(Cmd::Stop) | Err(RecvTimeoutError::Disconnected) => {
                stop_live(&mut held, &mut live, &keyed, &trips);
                break;
            }
            Err(RecvTimeoutError::Timeout) => {
                if live.is_none() {
                    if let Some(switch) = held.as_ref() {
                        let on = switch.is_keyed() || switch.unkey_pending();
                        keyed.store(on, Ordering::SeqCst);
                        trips.store(switch.watchdog_trips(), Ordering::SeqCst);
                    }
                }
            }
        }
    }
}

fn spawn_key(
    switch: PttSwitch,
    keyed: &Arc<AtomicBool>,
    trips: &Arc<AtomicU64>,
) -> io::Result<(Live, Receiver<io::Result<()>>)> {
    let (started_tx, started_rx) = mpsc::channel();
    let (back_tx, back_rx) = mpsc::channel();
    let flag = Arc::new(AtomicBool::new(false));
    let flag_thread = Arc::clone(&flag);
    let keyed = Arc::clone(keyed);
    let trips = Arc::clone(trips);
    let handle = thread::Builder::new()
        .name("ptt-guard".into())
        .spawn(move || {
            hold(switch, flag_thread, started_tx, back_tx, keyed, trips);
        })?;
    Ok((
        Live {
            flag,
            back: back_rx,
            handle,
        },
        started_rx,
    ))
}

fn hold(
    switch: PttSwitch,
    flag: Arc<AtomicBool>,
    started: Sender<io::Result<()>>,
    back: Sender<PttSwitch>,
    keyed: Arc<AtomicBool>,
    trips: Arc<AtomicU64>,
) {
    if let Err(err) = key_until_released(&switch, &flag, &started, &keyed) {
        keyed.store(false, Ordering::SeqCst);
        let _ = started.send(Err(err));
    } else {
        keyed.store(switch.is_keyed(), Ordering::SeqCst);
        trips.store(switch.watchdog_trips(), Ordering::SeqCst);
    }
    let _ = back.send(switch);
}

/// Key and hold the guard until `flag` is set or the watchdog ends the key.
/// The guard is dropped before this returns, so `switch` can be moved again.
fn key_until_released(
    switch: &PttSwitch,
    flag: &AtomicBool,
    started: &Sender<io::Result<()>>,
    keyed: &AtomicBool,
) -> io::Result<()> {
    let guard = switch.key()?;
    keyed.store(true, Ordering::SeqCst);
    let _ = started.send(Ok(()));
    while !flag.load(Ordering::SeqCst) && guard.holds() {
        thread::sleep(Duration::from_millis(10));
    }
    drop(guard);
    Ok(())
}

fn reclaim(
    held: &mut Option<PttSwitch>,
    live: &mut Option<Live>,
    keyed: &AtomicBool,
    trips: &AtomicU64,
) {
    let Some(returned) = live.as_ref().and_then(|job| job.back.try_recv().ok()) else {
        return;
    };
    if let Some(job) = live.take() {
        let _ = job.handle.join();
    }
    keyed.store(returned.is_keyed(), Ordering::SeqCst);
    trips.store(returned.watchdog_trips(), Ordering::SeqCst);
    *held = Some(returned);
}

fn stop_live(
    held: &mut Option<PttSwitch>,
    live: &mut Option<Live>,
    keyed: &AtomicBool,
    trips: &AtomicU64,
) {
    let Some(job) = live.take() else {
        return;
    };
    job.flag.store(true, Ordering::SeqCst);
    // A radio that answers slowly can take longer than any limit set here,
    // and without the switch nothing could be keyed again.
    let _ = job.handle.join();
    if let Ok(returned) = job.back.try_recv() {
        keyed.store(returned.is_keyed(), Ordering::SeqCst);
        trips.store(returned.watchdog_trips(), Ordering::SeqCst);
        *held = Some(returned);
    }
    keyed.store(false, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;
    use fathom_rig::ptt::FakePtt;

    #[test]
    fn the_watchdog_unkeys_and_a_release_does_too() {
        let fake = FakePtt::new();
        let tx = Tx::start(Box::new(fake.clone()), Duration::from_millis(80)).unwrap();
        tx.key(0).unwrap();
        assert!(tx.view().is_keyed());
        thread::sleep(Duration::from_millis(500));
        assert!(!tx.view().is_keyed(), "watchdog left the radio keyed");
        assert!(tx.view().trips() >= 1);
        assert!(!fake.is_keyed());

        // The same turn keys nothing more. The next one does.
        assert!(tx.key(0).is_err());
        assert!(!fake.is_keyed());
        tx.key(tx.view().trips()).unwrap();
        assert!(fake.is_keyed());
        tx.unkey();
        assert!(!tx.view().is_keyed());
        assert!(!fake.is_keyed());
    }
}
