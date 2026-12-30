// SPDX-License-Identifier: GPL-2.0-or-later

#![forbid(unsafe_code)]

//! Named instances of a desktop app.
//!
//! `--instance "40 m"` starts an app a second time beside the first. Each name
//! has a folder of its own, so settings, logs, window and media stay apart, and
//! the station tells the two by their client ids. Without a name an app is what
//! it always was.
//!
//! Starting the same instance again asks the one that runs for its window
//! instead of opening another that would write to the same files.
//!
//! ```
//! use fathom_instance::{Claim, Instance};
//!
//! let (instance, rest) = Instance::from_args(["--instance", "40 m", "x"])?;
//! assert_eq!(instance.title("FathomDigital"), "FathomDigital 40 m");
//! assert_eq!(rest, ["x"]);
//! let folder = instance.folder(&std::env::temp_dir().join("fathom-example"));
//! match instance.claim(&folder)? {
//!     // Keep it as long as the app runs, and look at `asked` now and then.
//!     Claim::First(only) => assert!(!only.asked()),
//!     // The other one shows its window. This start ends.
//!     Claim::Second => {}
//! }
//! # let _ = std::fs::remove_dir_all(std::env::temp_dir().join("fathom-example"));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LONGEST: usize = 24;
/// How long a second start waits for the first to answer.
const ANSWER: Duration = Duration::from_secs(3);
const LOOK: Duration = Duration::from_millis(50);

/// Which one of several running copies of an app this is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Instance {
    name: Option<String>,
}

impl Instance {
    /// The instance called `name`.
    ///
    /// # Errors
    ///
    /// The text says what a name may hold.
    pub fn named(name: &str) -> Result<Self, String> {
        let name = name.trim();
        let fits = !name.is_empty()
            && !name.starts_with('-')
            && name.chars().count() <= LONGEST
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || " -_".contains(c));
        if !fits {
            return Err(format!(
                "the name of an instance has 1 to {LONGEST} letters, digits, spaces, - or _"
            ));
        }
        Ok(Self {
            name: Some(name.into()),
        })
    }

    /// Take `--instance NAME` or `--instance=NAME` out of `args`, which does
    /// not hold the program's own name. The rest comes back in its order.
    ///
    /// # Errors
    ///
    /// The name is missing, given twice, or refused by [`Instance::named`].
    pub fn from_args<T: Into<String>>(
        args: impl IntoIterator<Item = T>,
    ) -> Result<(Self, Vec<String>), String> {
        let mut found: Option<Self> = None;
        let mut rest = Vec::new();
        let mut args = args.into_iter().map(Into::into);
        while let Some(arg) = args.next() {
            let name = if arg == "--instance" {
                args.next().ok_or("--instance needs a name")?
            } else if let Some(name) = arg.strip_prefix("--instance=") {
                name.into()
            } else {
                rest.push(arg);
                continue;
            };
            if found.replace(Self::named(&name)?).is_some() {
                return Err("--instance was given twice".into());
            }
        }
        Ok((found.unwrap_or_default(), rest))
    }

    /// Its name. None for the usual one.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// `text`, followed by the name when there is one. For a window's title and
    /// for the client id at the station.
    #[must_use]
    pub fn title(&self, text: &str) -> String {
        match &self.name {
            Some(name) => format!("{text} {name}"),
            None => text.into(),
        }
    }

    /// The folder of this instance, when `base` is that of the app. Names that
    /// differ only in case share one.
    #[must_use]
    pub fn folder(&self, base: &Path) -> PathBuf {
        match &self.name {
            Some(name) => base.join("instances").join(stem(name)),
            None => base.into(),
        }
    }

    /// Be the only one of this instance, whose folder is `folder`, or ask the
    /// one that runs for its window. The system lets go of the claim however
    /// the app ends.
    ///
    /// # Errors
    ///
    /// The folder cannot be written, or the one that runs does not answer.
    pub fn claim(&self, folder: &Path) -> io::Result<Claim> {
        self.claim_within(folder, ANSWER)
    }

    fn claim_within(&self, folder: &Path, most: Duration) -> io::Result<Claim> {
        fs::create_dir_all(folder)?;
        let mut options = OpenOptions::new();
        options.create(true).truncate(false).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let lock = options.open(folder.join("window.lock"))?;
        let wish = folder.join("window.wanted");
        let until = Instant::now() + most;
        let mut asked = false;
        loop {
            match lock.try_lock() {
                Ok(()) => {
                    // Nobody is there to answer it any more.
                    let _ = fs::remove_file(&wish);
                    return Ok(Claim::First(Only { wish, _lock: lock }));
                }
                Err(TryLockError::Error(err)) => return Err(err),
                Err(TryLockError::WouldBlock) => {}
            }
            if asked && !wish.exists() {
                return Ok(Claim::Second);
            }
            if Instant::now() >= until {
                let _ = fs::remove_file(&wish);
                return Err(io::Error::new(
                    io::ErrorKind::ResourceBusy,
                    match &self.name {
                        Some(name) => format!("{name} is running already and does not answer"),
                        None => "it is running already and does not answer".into(),
                    },
                ));
            }
            if !asked {
                fs::write(&wish, b"")?;
                asked = true;
            }
            std::thread::sleep(LOOK);
        }
    }
}

/// What came of [`Instance::claim`].
#[derive(Debug)]
pub enum Claim {
    /// This is the only one now, for as long as the value is kept.
    First(Only),
    /// Another one runs and was asked for its window.
    Second,
}

/// The claim of a running app.
#[derive(Debug)]
pub struct Only {
    wish: PathBuf,
    _lock: File,
}

impl Only {
    /// Whether another start wanted the window since the last look. Show it
    /// then. Look every few tenths of a second.
    #[must_use]
    pub fn asked(&self) -> bool {
        fs::remove_file(&self.wish).is_ok()
    }
}

/// The same for names that differ only in case, and safe on every system.
fn stem(name: &str) -> String {
    name.to_lowercase()
        .bytes()
        .fold("i-".to_string(), |all, b| match b {
            b'a'..=b'z' | b'0'..=b'9' => all + &char::from(b).to_string(),
            _ => format!("{all}_{b:02x}"),
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("fathom-instance-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_name_is_taken_from_the_arguments() {
        let read = |args: &[&str]| Instance::from_args(args.iter().copied());
        let (plain, rest) = read(&["file.wav", "--fast"]).unwrap();
        assert_eq!((plain.name(), rest.len()), (None, 2));
        for args in [
            &["--instance", "40 m", "file.wav"][..],
            &["file.wav", "--instance=40 m"],
        ] {
            let (named, rest) = read(args).unwrap();
            assert_eq!(named.name(), Some("40 m"));
            assert_eq!(rest, ["file.wav"]);
        }
        for bad in [
            &["--instance"][..],
            &["--instance", ""],
            &["--instance", "--fast"],
            &["--instance", "../else"],
            &["--instance", "a\nb"],
            &["--instance", "a much too long name here"],
            &["--instance", "a", "--instance", "b"],
        ] {
            assert!(read(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn each_name_has_its_own_folder_and_the_usual_one_keeps_its_own() {
        let base = Path::new("data");
        let of = |name| Instance::named(name).unwrap().folder(base);
        assert_eq!(Instance::default().folder(base), base);
        assert_eq!(of("40 m"), of("40 M"));
        assert_ne!(of("40 m"), of("40_m"));
        // A name the system keeps for itself is no trouble.
        assert!(of("con").ends_with("instances/i-con"));
        assert_eq!(Instance::default().title("App"), "App");
    }

    #[test]
    fn a_second_start_asks_the_first_for_its_window() {
        let dir = folder("second");
        let usual = Instance::default();
        let Claim::First(first) = usual.claim(&dir).unwrap() else {
            panic!("nobody else runs");
        };
        assert!(!first.asked());
        let there = dir.clone();
        let second = std::thread::spawn(move || Instance::default().claim(&there).unwrap());
        let until = Instant::now() + Duration::from_secs(5);
        while !first.asked() {
            assert!(Instant::now() < until, "it was not asked");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(second.join().unwrap(), Claim::Second));
        // Another name is another window.
        let other = Instance::named("40 m").unwrap();
        let own = other.folder(&dir);
        assert!(matches!(other.claim(&own).unwrap(), Claim::First(_)));
        drop(first);
        assert!(matches!(usual.claim(&dir).unwrap(), Claim::First(_)));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn one_that_hangs_is_named_and_a_wish_left_behind_is_not_answered() {
        let dir = folder("hangs");
        let usual = Instance::default();
        let first = usual.claim(&dir).unwrap();
        let err = usual
            .claim_within(&dir, Duration::from_millis(100))
            .unwrap_err();
        assert!(err.to_string().contains("does not answer"));
        drop(first);
        fs::write(dir.join("window.wanted"), b"").unwrap();
        let Claim::First(only) = usual.claim(&dir).unwrap() else {
            panic!("nobody else runs");
        };
        assert!(!only.asked());
        let _ = fs::remove_dir_all(dir);
    }
}
