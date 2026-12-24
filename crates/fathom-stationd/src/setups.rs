// SPDX-License-Identifier: MIT

//! Station setups kept under a name: the options that start this radio,
//! sound card, antenna and amplifier, so they are typed once.
//!
//! A setup never holds `--arm-tx`. Transmitting is allowed anew at each start.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const MOST: usize = 50;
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
