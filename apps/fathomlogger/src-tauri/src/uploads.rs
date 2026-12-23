//! Sending queued contacts to the services the operator uses.
//!
//! LoTW takes only signed contacts. ARRL's TQSL program holds the certificate,
//! signs and uploads, so this starts it and reads how it ended. The operator
//! picks the program with the system's file dialog; the page cannot name one.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use fathomlogger_core::Callsign;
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
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Choice {
    lotw: Lotw,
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
    /// The service could not be reached. This does not count as a try.
    Later(String),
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
        std::fs::write(&self.file, text)
            .map_err(|e| format!("cannot keep the upload settings: {e}"))?;
        *now = next;
        Ok(())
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
        let location = location.trim();
        if location.len() > 100 || location.chars().any(char::is_control) {
            return Err("that is not a station location".into());
        }
        let call = match call.trim() {
            "" => String::new(),
            call => Callsign::parse(call)
                .map_err(|e| e.to_string())?
                .as_str()
                .to_ascii_uppercase(),
        };
        self.change(|c| {
            c.lotw.location = location.into();
            c.lotw.call = call;
        })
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
        1 | 3 | 11 => Outcome::Later(told),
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
            Outcome::Later(_)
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
