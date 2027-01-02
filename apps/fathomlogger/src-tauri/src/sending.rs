//! Sending the queues: when the operator asks, and by itself for the services
//! where that is switched on.
//!
//! By itself, a contact goes out once it has waited two minutes, so a slip can
//! still be corrected. Without a network it is tried again later. Anything
//! else that stops the sending, such as a password that is not accepted, holds
//! it until the operator steps in: a service can shut out an app that keeps
//! trying.

use std::collections::HashMap;

use fathomlogger_core::SyncTarget;

use crate::desk::{Desk, Ran};
use crate::services;
use crate::uploads::{self, Uploads};

/// How long a contact waits before it goes out by itself.
const SETTLE_MS: i64 = 2 * 60_000;
const EVERY_MS: i64 = 5 * 60_000;
/// LoTW takes whole logs, and each run starts TQSL.
const LOTW_EVERY_MS: i64 = 30 * 60_000;

/// Send what waits for `target` and was queued by `until_ms`.
fn send(desk: &Desk, uploads: &Uploads, target: SyncTarget, until_ms: i64) -> Result<Ran, String> {
    // LoTW's own program would not know of the switch.
    crate::net::allowed()?;
    if target == SyncTarget::Lotw {
        let view = uploads.lotw();
        if view.lotw.location.is_empty() || view.lotw.call.is_empty() {
            return Err("name the TQSL station location and its call first".into());
        }
        let program = view.found.ok_or("TQSL was not found. Choose it first")?;
        let most = uploads::LOTW_BATCH;
        let usual = uploads::Place {
            location: view.lotw.location,
            call: view.lotw.call,
        };
        return each(
            std::iter::once(usual).chain(view.lotw.others),
            |place: uploads::Place| {
                desk.run_queue(target, &place.call, most, most, until_ms, |contacts| {
                    let file = uploads::one_file(contacts);
                    let outcome = uploads::send_to_lotw(&program, &place.location, &file);
                    vec![outcome; contacts.len()]
                })
            },
        );
    }
    let (batch, most) = (services::batch(target), services::most(target));
    each(uploads.logins(target)?, |(account, secret)| {
        let login = services::Login {
            call: &account.call,
            secret: &secret,
            nickname: &account.nickname,
        };
        desk.run_queue(target, &account.call, batch, most, until_ms, |contacts| {
            services::send(target, &login, contacts)
        })
    })
}

/// Send for each account in turn, until one says that something is wrong.
fn each<T>(
    accounts: impl IntoIterator<Item = T>,
    mut send: impl FnMut(T) -> Result<Ran, String>,
) -> Result<Ran, String> {
    let mut all: Option<Ran> = None;
    for account in accounts {
        let ran = send(account)?;
        let stop = ran.offline || ran.trouble.is_some();
        all = Some(match all {
            Some(before) => before.and(ran),
            None => ran,
        });
        if stop {
            break;
        }
    }
    all.ok_or_else(|| "save the account first".into())
}

/// Send everything that waits for `target`, because the operator asked.
pub fn send_now(desk: &Desk, uploads: &Uploads, target: SyncTarget) -> Result<String, String> {
    let Ok(_one) = uploads.sending.try_lock() else {
        return Err("contacts are being sent already".into());
    };
    let ran = send(desk, uploads, target, i64::MAX)?;
    if ran.trouble.is_none() && !ran.offline {
        uploads.let_auto(target)?;
    }
    ran.said()
}

/// The sending that happens by itself.
#[derive(Default)]
pub struct Auto {
    next: HashMap<SyncTarget, i64>,
}

impl Auto {
    /// Send what is due. Called every so often.
    pub fn tick(&mut self, desk: &Desk, uploads: &Uploads, now_ms: i64) {
        self.tick_by(desk, uploads, now_ms, |target, until| {
            send(desk, uploads, target, until)
        });
    }

    fn tick_by(
        &mut self,
        desk: &Desk,
        uploads: &Uploads,
        now_ms: i64,
        mut send: impl FnMut(SyncTarget, i64) -> Result<Ran, String>,
    ) {
        for auto in uploads.auto() {
            let target = auto.target;
            let due = self.next.get(&target).copied().unwrap_or(0);
            // A clock set back must not stop the sending for long.
            if !auto.held.is_empty() || (now_ms < due && due - now_ms <= LOTW_EVERY_MS) {
                continue;
            }
            let until = now_ms - SETTLE_MS;
            if !desk.waits(target, until).unwrap_or(false) {
                continue;
            }
            let Ok(_one) = uploads.sending.try_lock() else {
                continue;
            };
            let every = if target == SyncTarget::Lotw {
                LOTW_EVERY_MS
            } else {
                EVERY_MS
            };
            self.next.insert(target, now_ms + every);
            let trouble = match send(target, until) {
                Ok(ran) => ran.trouble,
                Err(why) => Some(why),
            };
            if let Some(why) = trouble {
                // Unsaved, it would only be tried once more after a restart.
                let _ = uploads.hold_auto(target, &why);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contacts_made_as_another_call_go_out_with_its_own_account() {
        let dir = std::env::temp_dir().join(format!("fathomlogger-calls-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        let target = SyncTarget::Hrdlog;
        desk.set_sync_target(target, true).unwrap();
        for (call, own) in [
            ("K1ABC", "N0CALL"),
            ("K1ABD", "N0CALL/P"),
            ("K1AMXT", "W1AMXY"),
        ] {
            let edit = serde_json::json!({ "call": own }).to_string();
            desk.save_profile(&serde_json::from_str(&edit).unwrap())
                .unwrap();
            let line = EntryLine {
                call: call.into(),
                freq_hz: Some(14_025_000),
                mode: "CW".into(),
                ..EntryLine::default()
            };
            let at = fathomlogger_core::utc_from_ms(1_797_000_000_000).unwrap();
            desk.log(&line, true, at).unwrap();
        }
        let run = |outcome: Outcome| {
            let mut went = Vec::new();
            let ran = each(["N0CALL", "N0CALL/P"], |own| {
                desk.run_queue(target, own, 9, 99, i64::MAX, |contacts| {
                    went.extend(contacts.iter().map(|c| (own, c.adif.clone())));
                    vec![outcome.clone(); contacts.len()]
                })
            })
            .unwrap();
            (ran, went)
        };
        // One that is not let in stops the rest.
        let (ran, went) = run(Outcome::Offline("away".into()));
        assert!(ran.offline && went.len() == 1);
        for job in desk.unsent(target, 9).unwrap() {
            assert!(job.error.is_none() || job.call == "K1ABC");
        }
        let (ran, went) = run(Outcome::Sent);
        assert_eq!(went.len(), 2);
        assert!(went[0].0 == "N0CALL" && went[0].1.contains("K1ABC"));
        assert!(went[1].0 == "N0CALL/P" && went[1].1.contains("K1ABD"));
        let said = ran.said().unwrap();
        assert!(
            said.ends_with("1 contact not made as N0CALL or N0CALL/P in the queue"),
            "{said}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    use crate::uploads::Outcome;
    use fathomlogger_core::EntryLine;

    #[test]
    fn it_sends_by_itself_only_what_has_settled_and_stops_at_trouble() {
        let dir = std::env::temp_dir().join(format!("fathomlogger-auto-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("log.sqlite");
        let desk = Desk::open(&path).unwrap();
        let uploads = Uploads::open(&path);
        let target = SyncTarget::Hrdlog;
        desk.set_sync_target(target, true).unwrap();
        desk.save_profile(&serde_json::from_str(r#"{"call":"N0CALL"}"#).unwrap())
            .unwrap();
        let log = |call: &str| {
            let line = EntryLine {
                call: call.into(),
                freq_hz: Some(14_025_000),
                mode: "CW".into(),
                ..EntryLine::default()
            };
            let at = fathomlogger_core::utc_from_ms(1_797_000_000_000).unwrap();
            desk.log(&line, true, at).unwrap();
        };
        log("K1ABC");
        let start = crate::desk::now_ms();
        let mut auto = Auto::default();
        // Each run gives what the service said and counts the contacts it got.
        let mut tick = |after: i64, outcome: Outcome| {
            let mut got = 0;
            auto.tick_by(&desk, &uploads, start + after, |target, until| {
                desk.run_queue(target, "N0CALL", 9, 99, until, |contacts| {
                    got += contacts.len();
                    vec![outcome.clone(); contacts.len()]
                })
            });
            got
        };
        assert_eq!(tick(SETTLE_MS * 9, Outcome::Sent), 0, "off to begin with");
        assert!(uploads.set_auto(SyncTarget::CallsignLookup, true).is_err());
        uploads.set_auto(target, true).unwrap();
        assert_eq!(tick(SETTLE_MS / 2, Outcome::Sent), 0, "not settled");
        let first = SETTLE_MS + 1_000;
        // Away: tried again later, for as long as it takes.
        assert_eq!(tick(first, Outcome::Offline("away".into())), 1);
        assert_eq!(tick(first + 1_000, Outcome::Sent), 0, "too soon");
        let later = first + EVERY_MS + SETTLE_MS;
        assert_eq!(tick(later, Outcome::Later("wrong code".into())), 1);
        assert_eq!(tick(later + EVERY_MS * 4, Outcome::Sent), 0, "held");
        assert!(Uploads::open(&path).auto()[0].held.contains("wrong code"));
        // The operator sorted it out.
        uploads.let_auto(target).unwrap();
        assert_eq!(tick(later + EVERY_MS * 4, Outcome::Sent), 1);
        assert_eq!(tick(later + EVERY_MS * 8, Outcome::Sent), 0, "all sent");
        uploads.set_auto(target, false).unwrap();
        uploads.let_auto(target).unwrap();
        assert!(uploads.auto().is_empty());
        drop(desk);
        let _ = std::fs::remove_dir_all(dir);
    }
}
