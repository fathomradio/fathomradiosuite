//! Sending queued contacts to the services the operator uses.
//!
//! LoTW takes only signed contacts. ARRL's TQSL program holds the certificate,
//! signs and uploads, so this starts it and reads how it ended. The operator
//! picks the program with the system's file dialog; the page cannot name one.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use fathomlogger_adif::AdifFile;
use fathomlogger_core::{Callsign, SyncTarget};
use serde::{Deserialize, Serialize};

/// Signing and sending a large log takes a while.
const LONGEST: Duration = Duration::from_secs(600);
const MAX_SAID: u64 = 1_000_000;
/// The most contacts in one file for TQSL.
pub const LOTW_BATCH: usize = 5_000;

/// How to reach LoTW. Holds no password: TQSL keeps the certificate.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Lotw {
    /// Where TQSL is, when it is not in a usual place.
    pub program: Option<PathBuf>,
    /// The name of the station location in TQSL.
    pub location: String,
    /// The call that location signs for.
    pub call: String,
    /// Locations for contacts made as other calls.
    pub others: Vec<Place>,
}

/// A TQSL station location and the call it signs for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Place {
    pub location: String,
    pub call: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Choice {
    lotw: Lotw,
    /// The targets that send by themselves, each with why it is held, or empty.
    auto: BTreeMap<String, String>,
    accounts: BTreeMap<String, Account>,
    /// Accounts for contacts made as other calls, by target.
    others: BTreeMap<String, Vec<Account>>,
}

/// The most calls beside the usual one.
const MOST_OTHERS: usize = 20;

/// Who a service knows the operator as. The key, token, password or upload
/// code is in the system's own password store, never in this file.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Account {
    pub call: String,
    /// The QTH nickname, for eQSL.
    pub nickname: String,
    /// Whether the password store holds its secret.
    pub saved: bool,
    /// Where the next fetch of confirmations starts, in the service's own
    /// words. Empty before the first.
    pub since: String,
    /// When confirmations were last fetched, or 0.
    pub fetched_ms: i64,
    /// Why the last fetch failed, or empty.
    pub problem: String,
}

#[derive(Debug, Serialize)]
pub struct AccountView {
    pub target: SyncTarget,
    #[serde(flatten)]
    pub account: Account,
    /// Accounts for contacts made as other calls.
    pub others: Vec<Account>,
}

/// A target that sends by itself.
#[derive(Debug, Serialize)]
pub struct AutoView {
    pub target: SyncTarget,
    /// Why it has stopped, until the operator sends once or switches it on
    /// again. Empty while it runs.
    pub held: String,
}

/// The services this app reaches itself.
pub const SERVICES: [SyncTarget; 4] = [
    SyncTarget::Qrz,
    SyncTarget::ClubLog,
    SyncTarget::Eqsl,
    SyncTarget::Hrdlog,
];

/// The services with an account: the ones above, and LoTW's website, which
/// confirmations are fetched from.
const ACCOUNTS: [SyncTarget; 5] = [
    SyncTarget::Lotw,
    SyncTarget::Qrz,
    SyncTarget::ClubLog,
    SyncTarget::Eqsl,
    SyncTarget::Hrdlog,
];

/// A contact to send, as ADIF.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contact {
    pub adif: String,
    /// What the service got for it before it was corrected.
    pub before: Option<String>,
}

fn entry(target: SyncTarget, call: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new("FathomLogger", &format!("{} {call}", target.as_str())).map_err(no_store)
}

/// Keep `secret` in the system's password store under `name`.
pub(crate) fn save_secret(name: &str, secret: &str) -> Result<(), String> {
    keyring::Entry::new("FathomLogger", name)
        .and_then(|e| e.set_password(secret))
        .map_err(no_store)
}

pub(crate) fn read_secret(name: &str) -> Result<String, String> {
    keyring::Entry::new("FathomLogger", name)
        .and_then(|e| e.get_password())
        .map_err(no_store)
}

pub(crate) fn forget_secret(name: &str) -> Result<(), String> {
    match keyring::Entry::new("FathomLogger", name).and_then(|e| e.delete_credential()) {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(no_store(e)),
    }
}

fn no_store(e: keyring::Error) -> String {
    format!("the system's password store: {e}")
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LotwView {
    #[serde(flatten)]
    pub lotw: Lotw,
    /// The program that would be started, or null when none was found.
    pub found: Option<PathBuf>,
}

pub struct Uploads {
    file: PathBuf,
    choice: Mutex<Choice>,
    /// Held while something is being sent.
    pub sending: Mutex<()>,
}

/// What became of contacts that were sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Sent,
    /// The service could not be reached or does not know the operator. Nothing
    /// more is sent now, and this does not count as a try.
    Later(String),
    /// The service could not be reached. It passes without the operator.
    Offline(String),
    /// Sending the same again would not help.
    Refused(String),
}

impl Uploads {
    pub fn open(logbook: &Path) -> Self {
        let file = logbook.with_extension("uploads.json");
        let choice = std::fs::read(&file)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        Self {
            file,
            choice: Mutex::new(choice),
            sending: Mutex::new(()),
        }
    }

    fn choice(&self) -> MutexGuard<'_, Choice> {
        self.choice.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn change(&self, change: impl FnOnce(&mut Choice)) -> Result<(), String> {
        let mut now = self.choice();
        let mut next = now.clone();
        change(&mut next);
        let text = serde_json::to_vec_pretty(&next).map_err(|e| e.to_string())?;
        crate::keep::write(&self.file, text)
            .map_err(|e| format!("cannot keep the upload settings: {e}"))?;
        *now = next;
        Ok(())
    }

    pub fn auto(&self) -> Vec<AutoView> {
        let choice = self.choice();
        let view = |(target, held): (&String, &String)| {
            Some(AutoView {
                target: SyncTarget::parse(target)?,
                held: held.clone(),
            })
        };
        choice.auto.iter().filter_map(view).collect()
    }

    /// Have `target` send by itself, or not.
    pub fn set_auto(&self, target: SyncTarget, on: bool) -> Result<(), String> {
        if target != SyncTarget::Lotw && !SERVICES.contains(&target) {
            return Err("contacts cannot be sent there yet".into());
        }
        self.change(|c| {
            c.auto.remove(target.as_str());
            if on {
                c.auto.insert(target.as_str().into(), String::new());
            }
        })
    }

    /// Stop sending by itself because of `why`, until [`Uploads::let_auto`].
    pub fn hold_auto(&self, target: SyncTarget, why: &str) -> Result<(), String> {
        self.change(|c| {
            if let Some(held) = c.auto.get_mut(target.as_str()) {
                *held = why.into();
            }
        })
    }

    /// Whatever held it is over.
    pub fn let_auto(&self, target: SyncTarget) -> Result<(), String> {
        let held = self.choice().auto.get(target.as_str()).cloned();
        if held.is_none_or(|h| h.is_empty()) {
            return Ok(());
        }
        self.hold_auto(target, "")
    }

    pub fn accounts(&self) -> Vec<AccountView> {
        let choice = self.choice();
        ACCOUNTS
            .iter()
            .map(|&target| AccountView {
                target,
                account: choice
                    .accounts
                    .get(target.as_str())
                    .cloned()
                    .unwrap_or_default(),
                others: choice
                    .others
                    .get(target.as_str())
                    .cloned()
                    .unwrap_or_default(),
            })
            .collect()
    }

    /// Set who `target` knows the operator as. An empty `secret` keeps the one
    /// saved for the same call.
    pub fn set_account(
        &self,
        target: SyncTarget,
        call: &str,
        nickname: &str,
        secret: &str,
    ) -> Result<(), String> {
        // A LoTW user name need not be a call.
        let call = match call.trim() {
            name if target == SyncTarget::Lotw && !name.is_empty() => name.to_string(),
            call => Callsign::parse(call)
                .map_err(|e| e.to_string())?
                .as_str()
                .to_ascii_uppercase(),
        };
        let (nickname, secret) = (nickname.trim(), secret.trim());
        if call.len() > 100 || nickname.len() > 100 || secret.len() > 500 {
            return Err("that is too long".into());
        }
        if [call.as_str(), nickname, secret]
            .iter()
            .any(|t| t.chars().any(char::is_control))
        {
            return Err("that has characters no account uses".into());
        }
        let old = self.account(target)?;
        if self.others(target).iter().any(|o| o.call == call) {
            return Err(format!("{call} is one of the other calls already"));
        }
        if !secret.is_empty() {
            entry(target, &call)?
                .set_password(secret)
                .map_err(no_store)?;
        }
        let same = old.call == call;
        if old.saved && !same {
            forget(target, &old.call)?;
        }
        // Another account has other confirmations.
        let kept = if same && old.nickname == nickname {
            old.clone()
        } else {
            Account::default()
        };
        let account = Account {
            saved: !secret.is_empty() || (old.saved && same),
            call,
            nickname: nickname.into(),
            ..kept
        };
        self.change(|c| {
            c.accounts.insert(target.as_str().into(), account);
        })
    }

    fn others(&self, target: SyncTarget) -> Vec<Account> {
        let choice = self.choice();
        choice
            .others
            .get(target.as_str())
            .cloned()
            .unwrap_or_default()
    }

    /// Add an account for contacts made as another call, or give it a new
    /// secret.
    pub fn add_account(&self, target: SyncTarget, call: &str, secret: &str) -> Result<(), String> {
        if !SERVICES.contains(&target) {
            return Err("that service has no account here".into());
        }
        let call = plain_call(call)?;
        let secret = secret.trim();
        if secret.is_empty() || secret.len() > 500 || secret.chars().any(char::is_control) {
            return Err("type the password or key for that call".into());
        }
        if self.account(target)?.call == call {
            return Err(format!("{call} is the default call already"));
        }
        let mut others = self.others(target);
        if !others.iter().any(|o| o.call == call) {
            if others.len() >= MOST_OTHERS {
                return Err("that is too many calls".into());
            }
            others.push(Account {
                call: call.clone(),
                saved: true,
                ..Account::default()
            });
        }
        entry(target, &call)?
            .set_password(secret)
            .map_err(no_store)?;
        self.change(|c| {
            c.others.insert(target.as_str().into(), others);
        })
    }

    /// Drop the account of another call, with its secret.
    pub fn drop_account(&self, target: SyncTarget, call: &str) -> Result<(), String> {
        let mut others = self.others(target);
        let before = others.len();
        others.retain(|o| o.call != call);
        if others.len() == before {
            return Err(format!("{call} is not one of the other calls"));
        }
        forget(target, call)?;
        self.change(|c| {
            c.others.insert(target.as_str().into(), others);
        })
    }

    /// Every account of `target` that has a secret, the usual call first.
    pub fn logins(&self, target: SyncTarget) -> Result<Vec<(Account, String)>, String> {
        let others = self.others(target);
        if others.is_empty() || self.account(target)?.saved {
            let mut all = vec![self.login(target)?];
            for other in others {
                all.push(with_secret(target, other)?);
            }
            return Ok(all);
        }
        others
            .into_iter()
            .map(|other| with_secret(target, other))
            .collect()
    }

    /// Take the secret of `target` out of the password store.
    pub fn forget(&self, target: SyncTarget) -> Result<(), String> {
        let account = self.account(target)?;
        if account.saved {
            forget(target, &account.call)?;
        }
        self.change(|c| {
            if let Some(account) = c.accounts.get_mut(target.as_str()) {
                account.saved = false;
            }
        })
    }

    fn account(&self, target: SyncTarget) -> Result<Account, String> {
        if !ACCOUNTS.contains(&target) {
            return Err("that service has no account here".into());
        }
        let choice = self.choice();
        Ok(choice
            .accounts
            .get(target.as_str())
            .cloned()
            .unwrap_or_default())
    }

    /// Keep how a fetch of confirmations ended: where the next one starts, or
    /// why it failed.
    pub fn fetched(
        &self,
        target: SyncTarget,
        now_ms: i64,
        ended: Result<&str, &str>,
    ) -> Result<(), String> {
        self.change(|c| {
            let account = c.accounts.entry(target.as_str().into()).or_default();
            match ended {
                Ok(since) => {
                    account.since = since.into();
                    account.fetched_ms = now_ms;
                    account.problem.clear();
                }
                Err(why) => account.problem = why.into(),
            }
        })
    }

    /// The account of `target` and its secret.
    pub fn login(&self, target: SyncTarget) -> Result<(Account, String), String> {
        let account = self.account(target)?;
        if !account.saved {
            return Err("save the account first".into());
        }
        with_secret(target, account)
    }

    pub fn lotw(&self) -> LotwView {
        let lotw = self.choice().lotw.clone();
        let found = lotw.program.clone().or_else(|| {
            usual_places()
                .into_iter()
                .map(PathBuf::from)
                .find(|p| p.is_file())
        });
        LotwView { lotw, found }
    }

    pub fn choose_tqsl(&self, program: PathBuf) -> Result<(), String> {
        self.change(|c| c.lotw.program = Some(program))
    }

    /// Everything but the program, which only the file dialog names.
    pub fn set_lotw(&self, location: &str, call: &str) -> Result<(), String> {
        let location = plain_location(location)?;
        let call = match call.trim() {
            "" => String::new(),
            call => plain_call(call)?,
        };
        if self.choice().lotw.others.iter().any(|p| p.call == call) {
            return Err(format!("{call} is one of the other calls already"));
        }
        self.change(|c| {
            c.lotw.location = location;
            c.lotw.call = call;
        })
    }

    /// Name the station location that signs for another call. An empty one
    /// drops the call.
    pub fn set_place(&self, location: &str, call: &str) -> Result<(), String> {
        let location = plain_location(location)?;
        let call = plain_call(call)?;
        let now = self.choice().lotw.clone();
        if now.call == call {
            return Err(format!("{call} is the default call already"));
        }
        let mut others = now.others;
        others.retain(|p| p.call != call);
        if !location.is_empty() {
            if others.len() >= MOST_OTHERS {
                return Err("that is too many calls".into());
            }
            others.push(Place { location, call });
        }
        self.change(|c| c.lotw.others = others)
    }
}

fn with_secret(target: SyncTarget, account: Account) -> Result<(Account, String), String> {
    let secret = entry(target, &account.call)?
        .get_password()
        .map_err(no_store)?;
    Ok((account, secret))
}

fn plain_call(call: &str) -> Result<String, String> {
    let call = Callsign::parse(call.trim()).map_err(|e| e.to_string())?;
    Ok(call.as_str().to_ascii_uppercase())
}

fn plain_location(location: &str) -> Result<String, String> {
    let location = location.trim();
    if location.len() > 100 || location.chars().any(char::is_control) {
        return Err("that is not a station location".into());
    }
    Ok(location.into())
}

fn forget(target: SyncTarget, call: &str) -> Result<(), String> {
    match entry(target, call)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(no_store(e)),
    }
}

fn usual_places() -> Vec<&'static str> {
    if cfg!(windows) {
        vec![
            r"C:\Program Files (x86)\TrustedQSL\tqsl.exe",
            r"C:\Program Files\TrustedQSL\tqsl.exe",
        ]
    } else if cfg!(target_os = "macos") {
        vec![
            "/Applications/tqsl.app/Contents/MacOS/tqsl",
            "/Applications/TrustedQSL/tqsl.app/Contents/MacOS/tqsl",
        ]
    } else {
        vec!["/usr/bin/tqsl", "/usr/local/bin/tqsl"]
    }
}

/// The contacts as one ADIF file.
pub fn one_file(contacts: &[Contact]) -> String {
    let mut file = AdifFile::export(&[], env!("CARGO_PKG_VERSION"), &[]);
    file.records = contacts
        .iter()
        .filter_map(|c| fathomlogger_adif::parse(&c.adif).ok())
        .flat_map(|f| f.records)
        .collect();
    fathomlogger_adif::write(&file)
}

/// Sign the ADIF records in `adif` at `location` and upload them, by TQSL.
pub fn send_to_lotw(program: &Path, location: &str, adif: &str) -> Outcome {
    match run_tqsl(program, location, adif) {
        Ok(said) => read_tqsl(&said),
        Err(problem) => Outcome::Later(problem),
    }
}

fn run_tqsl(program: &Path, location: &str, adif: &str) -> Result<String, String> {
    // A folder of its own, since TQSL may write beside the file.
    let mut id = [0; 8];
    getrandom::fill(&mut id).map_err(|e| e.to_string())?;
    let name: String = id.iter().map(|b| format!("{b:02x}")).collect();
    let folder = std::env::temp_dir().join(format!("fathomlogger-lotw-{name}"));
    let mut private = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut private, 0o700);
    private
        .create(&folder)
        .map_err(|e| format!("{}: {e}", folder.display()))?;
    let ran = in_folder(program, location, adif, &folder);
    let _ = std::fs::remove_dir_all(&folder);
    ran
}

fn in_folder(program: &Path, location: &str, adif: &str, folder: &Path) -> Result<String, String> {
    let file = folder.join("fathomlogger.adi");
    std::fs::File::create_new(&file)
        .and_then(|mut f| f.write_all(adif.as_bytes()))
        .map_err(|e| format!("{}: {e}", file.display()))?;
    let mut child = Command::new(program)
        // Batch mode, no questions, leave out what LoTW has, and upload.
        .args(["-x", "-d", "-u", "-a", "compliant", "-l", location])
        .arg(&file)
        .current_dir(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("TQSL could not start: {e}"))?;
    let stderr = child.stderr.take();
    let reader = thread::spawn(move || {
        let mut said = Vec::new();
        if let Some(stderr) = stderr {
            let _ = stderr.take(MAX_SAID).read_to_end(&mut said);
        }
        String::from_utf8_lossy(&said).into_owned()
    });
    let began = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if began.elapsed() < LONGEST => thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("TQSL took over ten minutes and was stopped".into());
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(reader.join().unwrap_or_default())
}

/// How TQSL ended, by the last line of what it said:
/// `... Final Status: Description (Code)`.
fn read_tqsl(said: &str) -> Outcome {
    let status = said
        .lines()
        .rev()
        .find_map(|line| line.split_once("Final Status:"))
        .map(|(_, status)| status.trim());
    let Some((words, code)) = status.and_then(|s| {
        let (words, code) = s.strip_suffix(')')?.rsplit_once('(')?;
        Some((words.trim(), code.trim().parse::<u32>().ok()?))
    }) else {
        return Outcome::Refused("TQSL ended without saying how".into());
    };
    let told = format!("TQSL: {words} ({code})");
    match code {
        0 => Outcome::Sent,
        // Left out as duplicates means LoTW has them. Left out for their date
        // means it does not, and the code is the same for both.
        8 | 9 => {
            let lines: Vec<String> = said
                .lines()
                .filter(|l| !l.contains("Final Status:"))
                .map(str::to_ascii_lowercase)
                .collect();
            let any = |words: &[&str]| lines.iter().any(|l| words.iter().any(|w| l.contains(w)));
            if any(&["duplicate"]) && !any(&["date range", "out of range", "invalid", "error"]) {
                Outcome::Sent
            } else {
                Outcome::Refused(format!(
                    "{told}. Check the dates of your certificate in TQSL"
                ))
            }
        }
        // Nobody was there, or LoTW was away.
        11 => Outcome::Offline(told),
        1 | 3 => Outcome::Later(told),
        _ => Outcome::Refused(told),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tqsl_is_read_by_its_final_status() {
        let ended = |body: &str, status: &str| {
            read_tqsl(&format!("{body}\n05:57:39 PM: Final Status: {status}\n"))
        };
        assert_eq!(ended("", "Success (0)"), Outcome::Sent);
        assert_eq!(
            ended(
                "06:05:56 PM: /tmp/x.adi: 4 QSO records were duplicates",
                "Some QSOs were duplicates or out of date range (9)"
            ),
            Outcome::Sent
        );
        let refused = |o: Outcome| matches!(o, Outcome::Refused(_));
        // Nothing says they were duplicates.
        assert!(refused(ended(
            "",
            "All QSOs were duplicates or out of date range (8)"
        )));
        assert!(refused(ended(
            "3 QSO records were duplicates\n1 QSO records were out of the QSL date range",
            "x (9)"
        )));
        assert!(refused(ended("", "rejected by LoTW (2)")));
        assert!(refused(read_tqsl("")));
        assert!(refused(read_tqsl("Final Status: odd")));
        assert!(matches!(
            ended("", "LoTW Connection error (11)"),
            Outcome::Offline(_)
        ));
    }

    #[test]
    fn the_location_is_kept_and_checked() {
        let dir = std::env::temp_dir().join(format!("fathomlogger-uploads-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("log.sqlite");
        let uploads = Uploads::open(&log);
        assert!(uploads.set_lotw("Ho\nme", "N0CALL").is_err());
        assert!(uploads.set_lotw("Home", "not a call").is_err());
        uploads.set_lotw(" Home ", "n0call").unwrap();
        let lotw = Uploads::open(&log).lotw().lotw;
        assert_eq!(
            (lotw.location.as_str(), lotw.call.as_str()),
            ("Home", "N0CALL")
        );
        assert!(uploads.set_place("Hill", "N0CALL").is_err());
        uploads.set_place("Hill", "n0call/p").unwrap();
        uploads.set_place("Hill top", "N0CALL/P").unwrap();
        assert!(uploads.set_lotw("Home", "N0CALL/P").is_err());
        let others = Uploads::open(&log).lotw().lotw.others;
        assert_eq!(others.len(), 1);
        assert_eq!(others[0].location, "Hill top");
        uploads.set_place("", "N0CALL/P").unwrap();
        assert!(uploads.lotw().lotw.others.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_settings_file_never_holds_a_secret() {
        // A store in memory, so the test leaves the real one alone.
        keyring::set_default_credential_builder(keyring::mock::default_credential_builder());
        let dir =
            std::env::temp_dir().join(format!("fathomlogger-accounts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("log.sqlite");
        let uploads = Uploads::open(&log);
        let qrz = SyncTarget::Qrz;
        assert!(uploads.login(qrz).is_err(), "nothing saved");
        assert!(uploads
            .set_account(SyncTarget::CallsignLookup, "N0CALL", "", "x")
            .is_err());
        assert!(uploads.set_account(qrz, "N0CALL", "", "a\nb").is_err());
        uploads.set_account(qrz, "n0call", "", "ABCD-1234").unwrap();
        uploads.set_account(qrz, "N0CALL", "", "").unwrap();
        let view = &Uploads::open(&log).accounts()[1].account;
        assert_eq!((view.call.as_str(), view.saved), ("N0CALL", true));
        let kept = std::fs::read_to_string(log.with_extension("uploads.json")).unwrap();
        assert!(!kept.contains("ABCD"));
        // Another call has a key of its own.
        assert!(uploads.add_account(qrz, "N0CALL", "x").is_err());
        assert!(uploads.add_account(qrz, "N0CALL/P", " ").is_err());
        assert!(uploads
            .add_account(SyncTarget::Lotw, "N0CALL/P", "x")
            .is_err());
        uploads.add_account(qrz, "n0call/p", "WXYZ-9").unwrap();
        assert!(uploads.set_account(qrz, "N0CALL/P", "", "").is_err());
        let kept = std::fs::read_to_string(log.with_extension("uploads.json")).unwrap();
        assert!(!kept.contains("WXYZ"));
        assert_eq!(uploads.accounts()[1].others[0].call, "N0CALL/P");
        uploads.drop_account(qrz, "N0CALL/P").unwrap();
        assert!(uploads.accounts()[1].others.is_empty());
        // The key was for the other call.
        uploads.set_account(qrz, "K1ABC", "", "").unwrap();
        assert!(!uploads.accounts()[1].account.saved);

        // LoTW's website knows people by a name that need not be a call.
        let lotw = SyncTarget::Lotw;
        let mine = || uploads.accounts().remove(0).account;
        uploads.set_account(lotw, "some.name", "", "pw").unwrap();
        uploads.fetched(lotw, 7, Ok("2026-12-20 01:02:03")).unwrap();
        uploads.fetched(lotw, 9, Err("away")).unwrap();
        assert_eq!(
            (
                mine().since.as_str(),
                mine().fetched_ms,
                mine().problem.as_str()
            ),
            ("2026-12-20 01:02:03", 7, "away")
        );
        uploads.set_account(lotw, "some.name", "", "new").unwrap();
        assert!(
            !mine().since.is_empty(),
            "a new password is the same account"
        );
        uploads.set_account(lotw, "other", "", "pw").unwrap();
        assert!(mine().since.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn tqsl_gets_the_contacts_and_the_location_as_plain_arguments() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("fathomlogger-tqsl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("tqsl");
        let kept = dir.join("kept");
        let body = format!(
            "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\"; last=\"$a\"; done > '{0}'\ncat \"$last\" >> '{0}'\necho '1:00:00 PM: Final Status: Success (0)' >&2\n",
            kept.display()
        );
        std::fs::write(&program, body).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        // Only a shell would make this file.
        let mark = dir.join("mark");
        let location = format!("Home; touch {}", mark.display());
        let sent = send_to_lotw(&program, &location, "<CALL:5>K1ABC<EOR>");
        assert_eq!(sent, Outcome::Sent);
        let kept = std::fs::read_to_string(kept).unwrap();
        let args: Vec<_> = kept.lines().collect();
        assert_eq!(
            args[..7],
            ["-x", "-d", "-u", "-a", "compliant", "-l", &location]
        );
        assert!(!mark.exists());
        assert_eq!(args[8], "<CALL:5>K1ABC<EOR>");
        assert!(!Path::new(args[7]).exists(), "nothing is left behind");
        let absent = send_to_lotw(&dir.join("absent"), "Home", "");
        assert!(matches!(absent, Outcome::Later(_)));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
