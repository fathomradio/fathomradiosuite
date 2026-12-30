//! A folder on a USB stick, made before a trip, from which a spare computer
//! can take over: the whole log, the station, the lists kept offline and the
//! installers of the programs, each with its checksum.
//!
//! It is written to a new folder and read back before it counts as made.
//! Nothing secret goes into it: passwords and keys stay in this computer's
//! key store. It is not encrypted.

use std::fmt::Write as _;
use std::io::{Read, Write as _};
use std::path::{Path, PathBuf};

use fathomlogger_core::ProfileEdit;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::desk::Desk;
use crate::lists::Kind;

const SUMS: &str = "SHA256SUMS";
const LOG: &str = "log.adi";
const STATION: &str = "station.json";
const COUNTRIES: &str = "countries";
const LISTS: &str = "lists";
const PROGRAMS: &str = "programs";
const READ_ME: &str = "READ ME FIRST.txt";
/// A sum file longer than this is none of ours.
const MAX_SUMS: u64 = 1 << 20;
/// Endings of files that install a program, or prove that one is whole.
const INSTALLERS: [&str; 12] = [
    ".deb",
    ".rpm",
    ".appimage",
    ".dmg",
    ".pkg",
    ".msi",
    ".exe",
    ".zip",
    ".tar.gz",
    ".sig",
    ".asc",
    ".minisig",
];

/// What to put on the stick besides the log, the station and the lists.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wish {
    /// The stick, or any folder on it.
    pub folder: PathBuf,
    /// Where the downloaded installers are.
    pub programs: Option<PathBuf>,
    /// The country file in use.
    pub countries: Option<PathBuf>,
}

/// What a recovery folder holds.
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Recovery {
    pub folder: PathBuf,
    /// Contacts in its log. None when the log is missing or damaged.
    pub contacts: Option<usize>,
    /// Contacts in this computer's log that it lacks.
    pub lacks: usize,
    pub station: Option<String>,
    pub countries: bool,
    pub lists: Vec<Kind>,
    pub programs: Vec<String>,
    /// Files that are missing or not as they were written.
    pub damaged: Vec<String>,
}

/// What a spare computer took from one.
#[derive(Clone, Debug, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Taken {
    pub said: String,
    /// This computer's copy of the country file, to use from now on.
    pub countries: Option<PathBuf>,
}

fn told(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", path.display())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, b| {
        let _ = write!(text, "{b:02x}");
        text
    })
}

fn sum(file: &Path) -> std::io::Result<String> {
    let mut from = std::fs::File::open(file)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0; 1 << 16];
    loop {
        match from.read(&mut buf)? {
            0 => return Ok(hex(&hash.finalize())),
            n => hash.update(&buf[..n]),
        }
    }
}

/// Lines of `SHA256SUMS`: a sum, two spaces or a space and a star, a name.
/// None when one is something else or names a place outside the folder.
fn parse_sums(text: &str) -> Option<Vec<(String, String)>> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|line| {
            let (sum, name) = line.split_once(' ')?;
            let name = name.strip_prefix([' ', '*'])?;
            let good = sum.len() == 64
                && sum.bytes().all(|b| b.is_ascii_hexdigit())
                && !name.contains(['\\', ':'])
                && name
                    .split('/')
                    .all(|part| !part.is_empty() && part != "." && part != "..");
            good.then(|| (name.to_owned(), sum.to_ascii_lowercase()))
        })
        .collect()
}

fn read_sums(folder: &Path) -> Result<Vec<(String, String)>, String> {
    let file = folder.join(SUMS);
    let mut text = String::new();
    std::fs::File::open(&file)
        .and_then(|f| f.take(MAX_SUMS).read_to_string(&mut text))
        .map_err(told(&file))?;
    parse_sums(&text).ok_or_else(|| format!("{}: not a list of checksums", file.display()))
}

/// The installers of Fathom programs in `folder`. One that differs from the
/// folder's own `SHA256SUMS` is not worth taking along.
fn installers(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(told(folder))? {
        let path = entry.map_err(told(folder))?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = name.to_ascii_lowercase();
        let installs =
            name.starts_with("fathom") && INSTALLERS.iter().any(|end| name.ends_with(end));
        if installs && path.is_file() {
            found.push(path);
        }
    }
    if found.is_empty() {
        return Err(format!(
            "{}: no installer of a Fathom program is there",
            folder.display()
        ));
    }
    if folder.join(SUMS).is_file() {
        for (name, wanted) in read_sums(folder)? {
            let file = folder.join(&name);
            if found.contains(&file) && sum(&file).map_err(told(&file))? != wanted {
                return Err(format!(
                    "{}: not as its {SUMS} says. Download it again",
                    file.display()
                ));
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Writes files into the folder and keeps their sums.
struct Pack {
    folder: PathBuf,
    sums: String,
}

impl Pack {
    fn put(&mut self, name: &str, from: &mut dyn Read) -> Result<(), String> {
        let file = self.folder.join(name);
        let failed = told(&file);
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent).map_err(&failed)?;
        }
        let mut to = std::fs::File::create_new(&file).map_err(&failed)?;
        let mut hash = Sha256::new();
        let mut buf = vec![0; 1 << 16];
        loop {
            let n = from.read(&mut buf).map_err(&failed)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            to.write_all(&buf[..n]).map_err(&failed)?;
        }
        to.sync_all().map_err(&failed)?;
        let _ = writeln!(self.sums, "{}  {name}", hex(&hash.finalize()));
        Ok(())
    }

    fn copy(&mut self, name: &str, from: &Path) -> Result<(), String> {
        let mut from_file = std::fs::File::open(from).map_err(told(from))?;
        self.put(name, &mut from_file)
    }
}

fn read_me(contacts: usize, day: &str, programs: bool) -> String {
    let install = if programs {
        "1. Install FathomLogger from the folder \"programs\". It needs no network.\n"
    } else {
        "1. Install FathomLogger. Its installer is not here.\n"
    };
    format!(
        "FathomLogger recovery folder, made on {day} UTC with {contacts} contacts.\n\n\
         To go on with a spare computer:\n\n\
         {install}\
         2. In FathomLogger open Settings, \"Check this computer\", and press \"Read one in\".\n\
         3. Choose this folder. Contacts the log already has are not added twice.\n\
         4. Check the station and the clock before the first contact.\n\n\
         log.adi is the whole log as ADIF, which other loggers read too.\n\
         SHA256SUMS lists the checksum of each file.\n\
         Passwords and keys are not here. Nothing here is encrypted.\n"
    )
}

/// Make a recovery folder in `wish.folder` and read it back. An earlier one
/// stays as it is. One that cannot be finished is taken away again.
pub fn make(desk: &Desk, wish: &Wish, now_ms: i64) -> Result<Recovery, String> {
    if !wish.folder.is_dir() {
        return Err(format!(
            "{}: the folder is not there",
            wish.folder.display()
        ));
    }
    let programs = match &wish.programs {
        Some(folder) => installers(folder)?,
        None => Vec::new(),
    };
    let (date, _) = fathomlogger_core::utc_from_ms(now_ms).map_err(|e| e.to_string())?;
    let day = format!("{}-{:02}-{:02}", date.year(), date.month(), date.day());
    let (folder, partial) = (1..100)
        .map(|n| match n {
            1 => format!("FathomLogger recovery {day}"),
            n => format!("FathomLogger recovery {day} {n}"),
        })
        .map(|name| {
            let partial = wish.folder.join(format!("{name}.partial"));
            (wish.folder.join(name), partial)
        })
        .find(|(folder, partial)| !folder.exists() && !partial.exists())
        .ok_or("there are too many recovery folders from today")?;
    std::fs::create_dir(&partial).map_err(told(&partial))?;
    let mut pack = Pack {
        folder: partial.clone(),
        sums: String::new(),
    };
    let made = fill(desk, wish, &programs, &day, &mut pack)
        .and_then(|()| check(desk, &partial))
        .and_then(|made| match made.damaged.as_slice() {
            [] => Ok(made),
            [first, ..] => Err(format!("{first} reads back differently. Try another stick")),
        })
        .and_then(|made| {
            std::fs::rename(&partial, &folder).map_err(told(&folder))?;
            Ok(Recovery { folder, ..made })
        });
    if made.is_err() {
        // Made above, by this call.
        let _ = std::fs::remove_dir_all(&partial);
    }
    made
}

fn fill(
    desk: &Desk,
    wish: &Wish,
    programs: &[PathBuf],
    day: &str,
    pack: &mut Pack,
) -> Result<(), String> {
    let (log, contacts) = desk.as_adif()?;
    pack.put(LOG, &mut log.as_bytes())?;
    if let Some(p) = desk.info()?.profile {
        let edit = ProfileEdit {
            call: Some(p.call),
            operator: p.operator,
            grid: p.grid,
            power: p.power_w.map(|w| w.to_string()),
            antenna: p.antenna,
            rig: p.rig,
            // Where the spare computer will be is for its operator to say.
            place: None,
        };
        let text = serde_json::to_string_pretty(&edit).map_err(|e| e.to_string())?;
        pack.put(STATION, &mut text.as_bytes())?;
    }
    if let Some(file) = &wish.countries {
        pack.copy(COUNTRIES, file)?;
    }
    for (kind, file) in desk.lists.files() {
        pack.copy(&format!("{LISTS}/{}.tsv", kind.word()), &file)?;
    }
    for file in programs {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        pack.copy(&format!("{PROGRAMS}/{name}"), file)?;
    }
    let text = read_me(contacts, day, !programs.is_empty());
    pack.put(READ_ME, &mut text.as_bytes())?;
    let sums = pack.folder.join(SUMS);
    let mut file = std::fs::File::create_new(&sums).map_err(told(&sums))?;
    file.write_all(pack.sums.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(told(&sums))
}

/// Read every file of a recovery folder and compare it with its checksum.
pub fn check(desk: &Desk, folder: &Path) -> Result<Recovery, String> {
    if !folder.join(SUMS).is_file() {
        return Err(format!(
            "{}: not a recovery folder. Choose the folder that has {SUMS} in it",
            folder.display()
        ));
    }
    let mut found = Recovery {
        folder: folder.to_path_buf(),
        ..Recovery::default()
    };
    for (name, wanted) in read_sums(folder)? {
        if sum(&folder.join(&name)).ok().as_ref() != Some(&wanted) {
            found.damaged.push(name);
            continue;
        }
        if name == LOG {
            let there = crate::logfiles::read_backup(&folder.join(LOG))?;
            found.contacts = Some(there.len());
            found.lacks = desk.not_in(&there)?;
        } else if name == STATION {
            found.station = station(folder)?.call;
        } else if name == COUNTRIES {
            found.countries = true;
        } else if let Some(kind) = list_of(&name) {
            found.lists.push(kind);
        } else if let Some(program) = name.strip_prefix("programs/") {
            found.programs.push(program.to_owned());
        }
    }
    Ok(found)
}

fn list_of(name: &str) -> Option<Kind> {
    let word = name.strip_prefix("lists/")?.strip_suffix(".tsv")?;
    Kind::ALL.into_iter().find(|kind| kind.word() == word)
}

fn station(folder: &Path) -> Result<ProfileEdit, String> {
    let file = folder.join(STATION);
    let text = std::fs::read(&file).map_err(told(&file))?;
    serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", file.display()))
}

/// Read a recovery folder into this computer. It adds what is not here: new
/// contacts, a station when there is none, lists that are missing or older,
/// and with `countries` the country file. Nothing is sent, and a damaged file
/// is left out.
pub fn take(desk: &Desk, folder: &Path, countries: bool) -> Result<Taken, String> {
    let there = check(desk, folder)?;
    let mut said = Vec::new();
    if there.contacts.is_some() {
        said.push(match desk.take_recovered(&folder.join(LOG))? {
            0 => "This log already had every contact".into(),
            1 => "Added 1 contact".into(),
            n => format!("Added {n} contacts"),
        });
    }
    if there.station.is_some() && desk.info()?.profile.is_none() {
        let edit = station(folder)?;
        desk.save_profile(&edit)?;
        said.push(format!(
            "The station is {}",
            there.station.unwrap_or_default()
        ));
    }
    let mut lists = 0;
    for kind in &there.lists {
        let file = folder.join(LISTS).join(format!("{}.tsv", kind.word()));
        lists += usize::from(desk.lists.adopt(*kind, &file)?);
    }
    if lists > 0 {
        desk.lists_changed();
        said.push(match lists {
            1 => "Took 1 list".into(),
            n => format!("Took {n} lists"),
        });
    }
    let mut own_countries = None;
    if countries && there.countries {
        let own = desk.path().with_extension("countries");
        std::fs::copy(folder.join(COUNTRIES), &own).map_err(told(&own))?;
        own_countries = Some(own);
        said.push("Took the country file".into());
    }
    if !there.damaged.is_empty() {
        said.push(format!(
            "Left out what is damaged: {}",
            there.damaged.join(", ")
        ));
    }
    if said.is_empty() {
        said.push("There was nothing to take".into());
    }
    Ok(Taken {
        said: said.join(". "),
        countries: own_countries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::Logged;
    use fathomlogger_core::EntryLine;

    /// 2026-12-25 12:00 UTC.
    const NOW: i64 = 1_798_200_000_000;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fathomlogger-recovery-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn log(desk: &Desk, call: &str) {
        let line = EntryLine {
            call: call.into(),
            rst_sent: "599".into(),
            rst_rcvd: "579".into(),
            freq_hz: Some(14_025_000),
            mode: "CW".into(),
            ..EntryLine::default()
        };
        let logged = desk.log(&line, false, crate::desk::now()).unwrap();
        assert!(matches!(logged, Logged::Saved { .. }));
    }

    fn own(call: &str) -> ProfileEdit {
        ProfileEdit {
            call: Some(call.into()),
            grid: Some("FN31".into()),
            ..ProfileEdit::default()
        }
    }

    /// A stick with everything, made on one computer.
    fn stick(dir: &Path) -> (Desk, Recovery) {
        let downloads = dir.join("downloads");
        let usb = dir.join("usb");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&usb).unwrap();
        std::fs::write(downloads.join("fathomlogger_1.deb"), b"installer").unwrap();
        std::fs::write(downloads.join("holiday.zip"), b"photos").unwrap();
        std::fs::write(dir.join("cty.csv"), b"countries").unwrap();
        let lists = dir.join("log.lists");
        std::fs::create_dir_all(&lists).unwrap();
        std::fs::write(lists.join("parks.tsv"), "#5000\nK-0001\tA park\n").unwrap();
        let desk = Desk::open(&dir.join("log.sqlite")).unwrap();
        desk.save_profile(&own("K1AMXT")).unwrap();
        log(&desk, "K1ABC");
        log(&desk, "W1AMXY");
        let wish = Wish {
            folder: usb,
            programs: Some(downloads),
            countries: Some(dir.join("cty.csv")),
        };
        let made = make(&desk, &wish, NOW).unwrap();
        (desk, made)
    }

    #[test]
    fn a_spare_computer_takes_over_from_the_stick() {
        let (dir, spare) = (scratch("full"), scratch("spare"));
        let (desk, made) = stick(&dir);
        assert!(made.folder.ends_with("FathomLogger recovery 2026-12-25"));
        assert_eq!((made.contacts, made.lacks), (Some(2), 0));
        assert_eq!(made.station.as_deref(), Some("K1AMXT"));
        assert_eq!(made.lists, [Kind::Parks]);
        assert_eq!(made.programs, ["fathomlogger_1.deb"]);
        assert!(made.countries && made.damaged.is_empty());
        // Contacts made since are not on it.
        log(&desk, "N0CALL");
        assert_eq!(check(&desk, &made.folder).unwrap().lacks, 1);

        let other = Desk::open(&spare.join("log.sqlite")).unwrap();
        log(&other, "K1AMXR");
        let taken = take(&other, &made.folder, true).unwrap();
        assert_eq!(
            taken.said,
            "Added 2 contacts. The station is K1AMXT. Took 1 list. Took the country file"
        );
        assert_eq!(
            std::fs::read(taken.countries.unwrap()).unwrap(),
            b"countries"
        );
        assert_eq!(other.size().unwrap(), 3);
        let parks = |d: &Desk| d.lists.view().into_iter().find(|l| l.kind == Kind::Parks);
        assert_eq!(parks(&other).unwrap().fetched_ms, 5000);
        // Again adds nothing, and the station stays as it is here.
        other.save_profile(&own("K1AMXD")).unwrap();
        let taken = take(&other, &made.folder, false).unwrap();
        assert_eq!(taken.said, "This log already had every contact");
        assert_eq!(other.info().unwrap().profile.unwrap().call, "K1AMXD");
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(spare);
    }

    #[test]
    fn a_damaged_file_is_named_and_left_out() {
        let (dir, spare) = (scratch("damaged"), scratch("damaged-spare"));
        let (desk, made) = stick(&dir);
        let log = made.folder.join(LOG);
        let mut text = std::fs::read_to_string(&log).unwrap();
        text = text.replace("K1ABC", "K1ABD");
        std::fs::write(&log, text).unwrap();
        std::fs::remove_file(made.folder.join("programs/fathomlogger_1.deb")).unwrap();
        let found = check(&desk, &made.folder).unwrap();
        assert_eq!(found.damaged, [LOG, "programs/fathomlogger_1.deb"]);
        assert_eq!(found.contacts, None);
        let other = Desk::open(&spare.join("log.sqlite")).unwrap();
        let taken = take(&other, &made.folder, false).unwrap();
        assert!(taken.said.contains("Left out what is damaged: log.adi"));
        assert_eq!(other.size().unwrap(), 0);
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_dir_all(spare);
    }

    #[test]
    fn an_earlier_one_stays_and_a_bad_installer_stops_it() {
        let dir = scratch("again");
        let (desk, made) = stick(&dir);
        let mut wish = Wish {
            folder: dir.join("usb"),
            ..Wish::default()
        };
        let second = make(&desk, &wish, NOW).unwrap();
        assert!(second
            .folder
            .ends_with("FathomLogger recovery 2026-12-25 2"));
        assert!(made.folder.join(LOG).exists());

        let sums = format!("{}  fathomlogger_1.deb\n", "0".repeat(64));
        std::fs::write(dir.join("downloads").join(SUMS), sums).unwrap();
        wish.programs = Some(dir.join("downloads"));
        let err = make(&desk, &wish, NOW).unwrap_err();
        assert!(err.contains("Download it again"), "{err}");
        // A file that goes missing half way leaves nothing behind.
        wish.programs = None;
        wish.countries = Some(dir.join("gone.csv"));
        assert!(make(&desk, &wish, NOW).is_err());
        let there = std::fs::read_dir(dir.join("usb")).unwrap().count();
        assert_eq!(there, 2);
        wish.folder = dir.join("no-stick");
        assert!(make(&desk, &wish, NOW).unwrap_err().contains("not there"));
        assert!(check(&desk, &dir).unwrap_err().contains("not a recovery"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_list_of_sums_never_leads_outside_the_folder() {
        let sum = "a".repeat(64);
        let line = |name: &str| parse_sums(&format!("{sum}  {name}\n"));
        assert_eq!(line("lists/parks.tsv").unwrap()[0].0, "lists/parks.tsv");
        assert!(parse_sums(&format!("{sum} *log.adi")).is_some());
        for bad in ["../log.adi", "/etc/x", "a//b", "C:x", "a\\b", "."] {
            assert_eq!(line(bad), None, "{bad}");
        }
        assert_eq!(parse_sums("abc  log.adi"), None);
    }
}
