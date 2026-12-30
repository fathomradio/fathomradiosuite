// SPDX-License-Identifier: GPL-2.0-or-later

//! Station setups kept under a name: the options that start this radio,
//! sound card, antenna and amplifier, so they are typed once.
//!
//! A setup never holds `--arm-tx`. Transmitting is allowed anew at each start.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

const MOST: usize = 50;
/// Allowed anew at each start, and never by a click.
const NEVER: [&str; 2] = ["--arm-tx", "--tx-together"];
/// A station that cannot start ends within this long.
const START_WAIT: Duration = Duration::from_millis(1200);
const LONGEST_NAME: usize = 32;

type Setups = BTreeMap<String, Vec<String>>;

/// `fathom/setups.json` in the user's data folder.
pub fn default_file() -> Option<PathBuf> {
    // The gateway's folder is beside it.
    Some(fathom_gateway::default_dir()?.parent()?.join("setups.json"))
}

fn read(file: &Path) -> Result<Setups, String> {
    let text = match std::fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Setups::new()),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))
}

fn write(file: &Path, setups: &Setups) -> Result<(), String> {
    let problem = |e: std::io::Error| format!("{}: {e}", file.display());
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(problem)?;
    }
    let text = serde_json::to_string_pretty(setups).map_err(|e| e.to_string())?;
    // Beside it first, so a failed write leaves the old one whole.
    let partial = file.with_extension("partial");
    std::fs::write(&partial, text + "\n").map_err(problem)?;
    std::fs::rename(&partial, file).map_err(problem)
}

fn named(name: &str) -> Result<&str, String> {
    let name = name.trim();
    let plain = |c: char| c.is_alphanumeric() || " -_.".contains(c);
    if name.is_empty()
        || name.starts_with('-')
        || name.chars().count() > LONGEST_NAME
        || !name.chars().all(plain)
    {
        return Err(format!(
            "a setup's name has 1 to {LONGEST_NAME} letters, digits, spaces, - _ or ."
        ));
    }
    Ok(name)
}

/// A file beside the setups that belongs to one of them.
pub(crate) fn beside(file: &Path, what: &str, name: &str, kind: &str) -> PathBuf {
    let safe: String = name
        .trim()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    file.with_file_name(format!("{what}-{safe}.{kind}"))
}

/// The options saved as `name`.
pub fn options(file: &Path, name: &str) -> Result<Vec<String>, String> {
    let mut setups = read(file)?;
    setups.remove(name.trim()).ok_or_else(|| {
        if setups.is_empty() {
            "no setup is saved yet. Save one with fathom-stationd setup save NAME OPTIONS".into()
        } else {
            let names: Vec<_> = setups.keys().map(String::as_str).collect();
            format!("no setup is named {name}. Saved: {}", names.join(", "))
        }
    })
}

/// Save `options` as `name`, over an earlier one. `check` says whether the
/// station would start with them.
pub fn save(
    file: &Path,
    name: &str,
    options: &[String],
    check: impl Fn(&[String]) -> Result<(), String>,
) -> Result<(), String> {
    let name = named(name)?;
    for no in ["--arm-tx", "--tx-together", "--setup", "--setups"] {
        if options.iter().any(|o| o == no) {
            return Err(match no {
                "--arm-tx" | "--tx-together" => {
                    format!("a setup cannot hold {no}. Give it at each start")
                }
                _ => format!("a setup cannot hold {no}"),
            });
        }
    }
    check(options)?;
    let mut setups = read(file)?;
    setups.insert(name.into(), options.to_vec());
    if setups.len() > MOST {
        return Err(format!("at most {MOST} setups. Remove one first"));
    }
    write(file, &setups)
}

pub fn remove(file: &Path, name: &str) -> Result<(), String> {
    options(file, name)?;
    let mut setups = read(file)?;
    setups.remove(name.trim());
    write(file, &setups)
}

/// The name of every setup, and the radio it starts, when it names one.
pub fn names(file: &Path) -> Result<Vec<Saved>, String> {
    let radio = |options: &[String]| {
        let at = options.iter().position(|o| o == "--radio")?;
        options.get(at + 1).cloned()
    };
    Ok(read(file)?
        .into_iter()
        .map(|(name, options)| Saved {
            radio: radio(&options),
            name,
        })
        .collect())
}

/// A setup that the panel can start.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Saved {
    pub name: String,
    pub radio: Option<String>,
}

/// Start another station with a saved setup, without a window of its own. It
/// goes on when this one ends. What it writes goes to a file beside the
/// setups. It never starts armed.
pub fn start(file: &Path, name: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let options = options(file, name)?;
    // Not saved by this program, but the file is the operator's to change.
    if let Some(no) = options.iter().find(|o| NEVER.contains(&o.as_str())) {
        return Err(format!("this setup holds {no}. Start it by hand"));
    }
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let log = beside(file, "station", name, "log");
    let out = std::fs::File::create(&log).map_err(|e| format!("{}: {e}", log.display()))?;
    let mut command = Command::new(program);
    command
        .arg("--setups")
        .arg(file)
        .args(["--setup", name.trim()])
        .stdin(Stdio::null())
        .stdout(out.try_clone().map_err(|e| e.to_string())?)
        .stderr(out);
    // Ctrl+C in this station's terminal is not meant for the other one.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    {
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(
            &mut command,
            CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW,
        );
    }
    let mut child = command.spawn().map_err(|e| e.to_string())?;
    // One that cannot start says so at once.
    let until = Instant::now() + START_WAIT;
    while Instant::now() < until {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            let text = std::fs::read_to_string(&log).unwrap_or_default();
            let last = text.lines().rev().find(|l| !l.trim().is_empty());
            let why = last.unwrap_or("it ended at once");
            return Err(why.trim_start_matches("fathom-stationd: ").into());
        }
        thread::sleep(Duration::from_millis(50));
    }
    // Its end is taken note of, so that no dead process is left behind.
    let _ = thread::Builder::new()
        .name("station-started".into())
        .spawn(move || child.wait());
    Ok(())
}

/// Every setup, one to a line.
pub fn list(file: &Path) -> Result<String, String> {
    Ok(read(file)?
        .iter()
        .map(|(name, options)| format!("{name}\t{}\n", quoted(options)))
        .collect())
}

/// The options as they would be typed.
fn quoted(options: &[String]) -> String {
    let one = |o: &String| {
        if o.contains(char::is_whitespace) || o.is_empty() {
            format!("\"{o}\"")
        } else {
            o.clone()
        }
    };
    options.iter().map(one).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<String> {
        text.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn a_setup_is_kept_replaced_and_removed() {
        let dir = std::env::temp_dir().join(format!("fathom-setups-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("fathom").join("setups.json");
        let fine = |_: &[String]| Ok(());
        assert!(options(&file, "Shack").unwrap_err().contains("yet"));
        save(
            &file,
            " Shack ",
            &words("--panel --rigctld 127.0.0.1:4532"),
            fine,
        )
        .unwrap();
        save(
            &file,
            "Portable",
            &["--antenna".into(), "End fed".into()],
            fine,
        )
        .unwrap();
        save(&file, "Shack", &words("--panel"), fine).unwrap();
        assert_eq!(options(&file, "Shack").unwrap(), ["--panel"]);
        assert_eq!(
            list(&file).unwrap(),
            "Portable\t--antenna \"End fed\"\nShack\t--panel\n"
        );
        assert!(options(&file, "Home")
            .unwrap_err()
            .contains("Portable, Shack"));
        remove(&file, "Shack").unwrap();
        assert!(remove(&file, "Shack").is_err());

        // Nothing is kept of one that would not start, or that would arm.
        for (name, options) in [
            ("Bad", "--arm-tx"),
            ("Bad", "--setup Portable"),
            ("-x", ""),
            ("a/b", ""),
        ] {
            assert!(
                save(&file, name, &words(options), fine).is_err(),
                "{name} {options}"
            );
        }
        assert!(save(&file, "Bad", &[], |_| Err("no".into())).is_err());
        assert_eq!(list(&file).unwrap().lines().count(), 1);

        // A damaged file is not replaced by an empty one.
        std::fs::write(&file, "{").unwrap();
        assert!(save(&file, "New", &[], fine).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
