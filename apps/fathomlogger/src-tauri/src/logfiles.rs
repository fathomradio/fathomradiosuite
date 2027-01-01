//! Other programs' logs, read beside this one, and a second copy of new
//! contacts.
//!
//! A log file is only ever read. Its contacts are held in memory, where they
//! mark what is already worked, until the operator adds them to the log.
//! Taking the file away again changes neither it nor the log.
//!
//! The backup is an ADIF file that each new contact is added to as it is
//! stored. It is written apart from the logbook, so either can be lost.

use std::collections::{BTreeSet, HashMap};
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use fathomlogger_adif::AdifFile;
use fathomlogger_core::{Band, ModeFamily, Qso, SourceKey, SyncTarget, UtcDate};
use serde::{Deserialize, Serialize};

const MAX_FILE: u64 = 200_000_000;
/// Two programs may note the start of one contact a little apart.
const SAME_MINUTES: i64 = 5;
/// The services whose whole logbook can be fetched, with the name of the copy.
const FETCHED: [(SyncTarget, &str, &str); 2] = [
    (SyncTarget::Qrz, "qrz.adi", "QRZ Logbook"),
    (SyncTarget::ClubLog, "club-log.adi", "Club Log"),
];
const BACKUP_NAME: &str = "fathomlogger-backup.adi";

/// A log file and when it is read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LogFile {
    pub path: PathBuf,
    /// What the operator calls it, such as the program and its instance.
    pub name: String,
    pub at_start: bool,
    /// When an app joins the station.
    pub on_connect: bool,
    /// Whenever the file changes.
    pub on_change: bool,
    /// A button for it in the top bar.
    pub toolbar: bool,
    /// Put contacts the log lacks into it as soon as they are read.
    pub add: bool,
    /// Queue what is added for the upload targets.
    pub send: bool,
}

/// What the operator chose. Kept in a file beside the logbook.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Choice {
    files: Vec<LogFile>,
    /// Where the backup goes, if not beside the logbook.
    backup_folder: Option<PathBuf>,
    no_backup: bool,
}

/// When a file is read without being asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Moment {
    Start,
    Connect,
    Change,
}

#[derive(Default)]
struct Loaded {
    qsos: Vec<Qso>,
    /// Records that are not contacts.
    unread: usize,
    changed: Option<SystemTime>,
    size: u64,
    read_ms: i64,
}

pub struct LogFiles {
    file: PathBuf,
    beside: PathBuf,
    choice: Choice,
    loaded: HashMap<PathBuf, Loaded>,
    problems: HashMap<PathBuf, String>,
    pub backup_problem: Option<String>,
}

/// One log file, as the page shows it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileView {
    #[serde(flatten)]
    pub file: LogFile,
    /// Contacts held from it, or null while it is not loaded.
    pub contacts: Option<usize>,
    /// Those the log does not have.
    pub missing: usize,
    pub unread: usize,
    pub read_ms: Option<i64>,
    pub problem: Option<String>,
    /// The service it is a copy of, and when it was fetched.
    pub service: Option<SyncTarget>,
    pub fetched_ms: Option<i64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilesView {
    pub files: Vec<FileView>,
    /// Logs of decoders found on this computer and not in the list.
    pub found: Vec<LogFile>,
    pub backup: Option<PathBuf>,
    pub backup_problem: Option<String>,
    /// What to tell the operator, or empty.
    pub said: String,
}

impl LogFiles {
    /// Read the choices from beside `logbook`. Ones that cannot be read leave
    /// no log files and a backup in its usual place.
    pub fn open(logbook: &Path) -> Self {
        let file = logbook.with_extension("logfiles.json");
        let choice = std::fs::read(&file)
            .ok()
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default();
        Self {
            file,
            beside: logbook.parent().unwrap_or(Path::new("")).to_path_buf(),
            choice,
            loaded: HashMap::new(),
            problems: HashMap::new(),
            backup_problem: None,
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Choice)) -> Result<(), String> {
        let mut choice = self.choice.clone();
        change(&mut choice);
        let text = serde_json::to_vec_pretty(&choice).map_err(|e| e.to_string())?;
        crate::keep::write(&self.file, text)
            .map_err(|e| format!("cannot keep the list of log files: {e}"))?;
        self.choice = choice;
        Ok(())
    }

    /// Add a file, or change when it is read. The logbook itself is no log file.
    pub fn keep(&mut self, mut next: LogFile) -> Result<(), String> {
        if next.name.trim().is_empty() {
            next.name = named(&next.path);
        }
        if Some(&next.path) == self.backup_file().as_ref() {
            return Err("that is this log's own backup".into());
        }
        self.change(
            |choice| match choice.files.iter_mut().find(|f| f.path == next.path) {
                Some(file) => *file = next,
                None => choice.files.push(next),
            },
        )
    }

    /// The copy of the logbook at `target`, in a folder of its own.
    fn copy_of(&self, target: SyncTarget) -> Option<LogFile> {
        let (_, file, name) = FETCHED.iter().find(|(t, ..)| *t == target)?;
        Some(LogFile {
            path: self.file.with_extension("d").join(file),
            name: (*name).into(),
            at_start: true,
            ..LogFile::default()
        })
    }

    fn service_of(&self, path: &Path) -> Option<SyncTarget> {
        let own = |t: &SyncTarget| self.copy_of(*t).is_some_and(|f| f.path == path);
        FETCHED.iter().map(|(t, ..)| *t).find(own)
    }

    /// Keep a fetched logbook in place of the last one and read it. The
    /// choices made for the last one stay.
    pub fn keep_copy(
        &mut self,
        target: SyncTarget,
        adif: &str,
        now_ms: i64,
    ) -> Result<PathBuf, String> {
        let file = self.copy_of(target).ok_or("not a service with a logbook")?;
        let path = file.path.clone();
        let part = path.with_extension("part");
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new("")))
            .and_then(|()| std::fs::write(&part, adif))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        // One that cannot be read never replaces a good one.
        if let Err(problem) = read(&part, now_ms) {
            let _ = std::fs::remove_file(&part);
            return Err(problem);
        }
        std::fs::rename(&part, &path).map_err(|e| format!("{}: {e}", path.display()))?;
        if self.get(&path).is_none() {
            self.keep(file)?;
        }
        self.load(&path, now_ms)?;
        Ok(path)
    }

    /// Note why a fetch failed beside the copy there is.
    pub fn copy_failed(&mut self, target: SyncTarget, why: &str) {
        if let Some(file) = self.copy_of(target) {
            self.problems.insert(file.path, why.into());
        }
    }

    /// Take a file off the list. The file stays as it is, but a copy this app
    /// fetched goes too.
    pub fn forget(&mut self, path: &Path) -> Result<(), String> {
        self.unload(path);
        if self.service_of(path).is_some() {
            match std::fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!("{}: {e}", path.display()));
                }
                _ => {}
            }
        }
        self.change(|choice| choice.files.retain(|f| f.path != path))
    }

    pub fn unload(&mut self, path: &Path) {
        self.loaded.remove(path);
        self.problems.remove(path);
    }

    pub fn get(&self, path: &Path) -> Option<&LogFile> {
        self.choice.files.iter().find(|f| f.path == path)
    }

    /// Read a file again. One that cannot be read now, perhaps because its
    /// program is writing it, keeps what was read before.
    pub fn load(&mut self, path: &Path, now_ms: i64) -> Result<(), String> {
        if self.get(path).is_none() {
            return Err("that file is not in the list".into());
        }
        match read(path, now_ms) {
            Ok(loaded) => {
                self.problems.remove(path);
                self.loaded.insert(path.to_path_buf(), loaded);
                Ok(())
            }
            Err(problem) => {
                self.problems.insert(path.to_path_buf(), problem.clone());
                Err(problem)
            }
        }
    }

    /// The files due at `moment`.
    pub fn due(&self, moment: Moment) -> Vec<PathBuf> {
        let due = |f: &&LogFile| match moment {
            Moment::Start => f.at_start,
            Moment::Connect => f.on_connect,
            // Only while it is loaded, so an unloaded one stays away.
            Moment::Change => {
                f.on_change
                    && self.loaded.get(&f.path).is_some_and(|l| {
                        std::fs::metadata(&f.path)
                            .is_ok_and(|m| m.modified().ok() != l.changed || m.len() != l.size)
                    })
            }
        };
        let files = self.choice.files.iter().filter(due);
        files.map(|f| f.path.clone()).collect()
    }

    /// The contacts of one loaded file.
    pub fn contacts(&self, path: &Path) -> &[Qso] {
        self.loaded.get(path).map_or(&[], |l| &l.qsos)
    }

    /// The contacts of every loaded file that `log` lacks, each once.
    pub fn beside(&self, log: &[Qso]) -> Vec<Qso> {
        self.beside_since(log, None)
    }

    /// Only those from `day` on.
    pub fn beside_since(&self, log: &[Qso], day: Option<UtcDate>) -> Vec<Qso> {
        if self.loaded.is_empty() {
            return Vec::new();
        }
        let mut seen = Known::new(log);
        let mut more = Vec::new();
        for file in &self.choice.files {
            let new = |q: &&Qso| day.is_none_or(|day| q.qso_date >= day);
            for qso in self.contacts(&file.path).iter().filter(new) {
                if seen.add(qso) {
                    more.push(qso.clone());
                }
            }
        }
        more
    }

    pub fn view(&self, log: &[Qso], found: Vec<LogFile>, said: String) -> FilesView {
        let known = Known::new(log);
        let files = self.choice.files.iter().map(|file| {
            let loaded = self.loaded.get(&file.path);
            let service = self.service_of(&file.path);
            FileView {
                file: file.clone(),
                contacts: loaded.map(|l| l.qsos.len()),
                missing: loaded.map_or(0, |l| known.missing(&l.qsos).len()),
                unread: loaded.map_or(0, |l| l.unread),
                read_ms: loaded.map(|l| l.read_ms),
                problem: self.problems.get(&file.path).cloned(),
                fetched_ms: service.and_then(|_| changed_ms(&file.path)),
                service,
            }
        });
        let listed = |f: &LogFile| self.get(&f.path).is_some();
        FilesView {
            files: files.collect(),
            found: found.into_iter().filter(|f| !listed(f)).collect(),
            backup: self.backup_file(),
            backup_problem: self.backup_problem.clone(),
            said,
        }
    }

    pub fn backup_problem(&self) -> Option<String> {
        self.backup_problem.clone()
    }

    pub fn backup_file(&self) -> Option<PathBuf> {
        let folder = self.choice.backup_folder.as_ref().unwrap_or(&self.beside);
        (!self.choice.no_backup).then(|| folder.join(BACKUP_NAME))
    }

    /// Keep the backup in `folder`, beside the logbook, or not at all.
    pub fn set_backup(&mut self, on: bool, folder: Option<PathBuf>) -> Result<(), String> {
        self.backup_problem = None;
        self.change(|choice| {
            choice.no_backup = !on;
            choice.backup_folder = folder;
        })
    }

    /// Add new contacts to the backup. The log has them already, so a
    /// problem is told and stops nothing.
    pub fn back_up(&mut self, qsos: &[Qso]) {
        let Some(file) = self.backup_file().filter(|_| !qsos.is_empty()) else {
            return;
        };
        self.backup_problem = append(&file, qsos)
            .err()
            .map(|e| format!("not backed up to {}: {e}", file.display()));
    }
}

/// When a file was last written.
pub fn changed_ms(path: &Path) -> Option<i64> {
    let at = std::fs::metadata(path).ok()?.modified().ok()?;
    let since = at.duration_since(SystemTime::UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}

fn named(path: &Path) -> String {
    path.file_stem()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

fn read(path: &Path, now_ms: i64) -> Result<Loaded, String> {
    let told = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let about = std::fs::metadata(path).map_err(|e| told(&e))?;
    if !about.is_file() || about.len() > MAX_FILE {
        return Err(told(&"not a log file of a usual size"));
    }
    let text = fathomlogger_adif::read_text(path).map_err(|e| told(&e))?;
    let adif = fathomlogger_adif::parse(&text).map_err(|e| told(&e))?;
    let all = adif.records.len();
    let mut qsos = Vec::with_capacity(all);
    for fields in &adif.records {
        if let Ok(qso) = Qso::from_fields(fields) {
            if qso.validate().is_ok() {
                qsos.push(qso);
            }
        }
    }
    Ok(Loaded {
        unread: all - qsos.len(),
        qsos,
        changed: about.modified().ok(),
        size: about.len(),
        read_ms: now_ms,
    })
}

/// A call, a band and how it was worked.
type Slot = (String, Option<Band>, String);

/// Which contacts a log has, allowing for programs that wrote the same one
/// down a little differently.
pub struct Known {
    slots: HashMap<Slot, BTreeSet<i64>>,
}

impl Known {
    pub fn new(log: &[Qso]) -> Self {
        let mut known = Self {
            slots: HashMap::new(),
        };
        for qso in log {
            known.add(qso);
        }
        known
    }

    fn slot(qso: &Qso) -> (Slot, i64) {
        let band = qso.band.or_else(|| qso.freq_hz.and_then(Band::from_hz));
        let minute = qso.qso_date.julian_day() * 1440
            + i64::from(qso.time_on.hour()) * 60
            + i64::from(qso.time_on.minute());
        // Programs differ in whether FT4 is a mode or a submode, and in
        // naming the sideband.
        let mode = match (&qso.mode, &qso.submode) {
            (Some(mode), _) if mode.family() == ModeFamily::Phone => "PHONE",
            (Some(mode), Some(submode)) if mode.as_adif() == "MFSK" => submode,
            (Some(mode), _) => mode.as_adif(),
            (None, _) => "",
        };
        (
            (
                qso.call.as_str().to_ascii_uppercase(),
                band,
                mode.to_ascii_uppercase(),
            ),
            minute,
        )
    }

    pub fn has(&self, qso: &Qso) -> bool {
        let (slot, at) = Self::slot(qso);
        self.slots.get(&slot).is_some_and(|times| {
            times
                .range(at - SAME_MINUTES..=at + SAME_MINUTES)
                .next()
                .is_some()
        })
    }

    /// Whether it was new.
    fn add(&mut self, qso: &Qso) -> bool {
        let new = !self.has(qso);
        let (slot, at) = Self::slot(qso);
        self.slots.entry(slot).or_default().insert(at);
        new
    }

    pub fn missing(&self, qsos: &[Qso]) -> Vec<Qso> {
        let mut seen = BTreeSet::new();
        qsos.iter()
            .filter(|q| !self.has(q))
            .filter(|q| seen.insert(SourceKey::fingerprint(q).as_str().to_string()))
            .cloned()
            .collect()
    }
}

/// The contacts in a backup file. None when there is no file yet.
pub fn read_backup(file: &Path) -> Result<Vec<Qso>, String> {
    if !file.exists() {
        return Ok(Vec::new());
    }
    read(file, 0).map(|l| l.qsos)
}

/// Add contacts to the end of an ADIF file and wait until the disk has them.
fn append(file: &Path, qsos: &[Qso]) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        // A drive that is not there must not become a folder of its name.
        if !folder.as_os_str().is_empty() && !folder.is_dir() {
            return Err(std::io::Error::other("the folder is not there"));
        }
    }
    let text = fathomlogger_adif::write(&AdifFile::export(qsos, env!("CARGO_PKG_VERSION"), &[]));
    let upper = text.to_ascii_uppercase();
    let records = upper.find("<EOH>").map_or(0, |at| at + "<EOH>".len());
    let mut out = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(file)?;
    let end = whole(&mut out)?;
    out.set_len(end)?;
    out.seek(SeekFrom::End(0))?;
    let new = if end == 0 { &text } else { &text[records..] };
    out.write_all(new.as_bytes())?;
    if !new.ends_with('\n') {
        out.write_all(b"\n")?;
    }
    out.sync_data()
}

/// Where the last whole record ends. Power lost while writing leaves part of
/// one, whose stated length would swallow the next.
fn whole(file: &mut std::fs::File) -> std::io::Result<u64> {
    const LOOK: u64 = 64 * 1024;
    let size = file.seek(SeekFrom::End(0))?;
    let from = size.saturating_sub(LOOK);
    file.seek(SeekFrom::Start(from))?;
    let mut tail = Vec::new();
    file.read_to_end(&mut tail)?;
    let tail = tail.to_ascii_uppercase();
    let last = |tag: &[u8]| tail.windows(tag.len()).rposition(|w| w == tag);
    let Some(at) = last(b"<EOR>").or_else(|| last(b"<EOH>")) else {
        // Nothing of ours to cut back to.
        return if size == 0 || from == 0 && tail.iter().all(u8::is_ascii_whitespace) {
            Ok(0)
        } else {
            Err(std::io::Error::other("the file there is not a backup"))
        };
    };
    let end = at + 5;
    let blank = tail[end..]
        .iter()
        .take_while(|b| b.is_ascii_whitespace())
        .count();
    Ok(from + (end + blank) as u64)
}

/// Where decoders keep their logs, on this system.
pub fn log_folder() -> Option<PathBuf> {
    let set = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    if cfg!(windows) {
        set("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        set("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        set("XDG_DATA_HOME").or_else(|| set("HOME").map(|home| home.join(".local/share")))
    }
}

/// The decoder logs in `folder`. A program started under a name of its own
/// keeps a folder with that name, such as `WSJT-X - portable`.
pub fn discover(folder: &Path) -> Vec<LogFile> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<LogFile> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let ours = ["WSJT-X", "JTDX"].iter().any(|p| name.starts_with(p));
            let path = entry.path().join("wsjtx_log.adi");
            (ours && path.is_file()).then(|| LogFile {
                path,
                name,
                at_start: true,
                on_change: true,
                ..LogFile::default()
            })
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("fathomlogger-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn record(call: &str, time: &str, mode: &str) -> String {
        format!(
            "<CALL:{}>{call} <QSO_DATE:8>20261217 <TIME_ON:6>{time}00 <BAND:3>20m <MODE:{}>{mode} <EOR>\n",
            call.len(),
            mode.len()
        )
    }

    fn qso(call: &str, time: &str) -> Qso {
        let text = record(call, time, "FT8");
        let adif = fathomlogger_adif::parse(&format!("x<EOH>\n{text}")).unwrap();
        adif.valid_qsos().unwrap().remove(0)
    }

    #[test]
    fn named_instances_are_found_by_their_folders() {
        let dir = folder("discover");
        for name in ["WSJT-X", "WSJT-X - portable", "Other", "JTDX"] {
            std::fs::create_dir(dir.join(name)).unwrap();
            std::fs::write(dir.join(name).join("wsjtx_log.adi"), "x<EOH>").unwrap();
        }
        std::fs::create_dir(dir.join("WSJT-X - new")).unwrap();
        let names: Vec<_> = discover(&dir).into_iter().map(|f| f.name).collect();
        assert_eq!(names, ["JTDX", "WSJT-X", "WSJT-X - portable"]);
        assert!(discover(&dir.join("absent")).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_fetched_logbook_stays_until_it_is_removed_or_a_good_one_comes() {
        let dir = folder("fetched");
        let log = dir.join("log.sqlite");
        let mut files = LogFiles::open(&log);
        let one = format!("x<EOH>\n{}", record("K1ABC", "1944", "FT8"));
        let path = files.keep_copy(SyncTarget::Qrz, &one, 1).unwrap();
        assert!(files.keep_copy(SyncTarget::Qrz, "<CALL:99>K", 2).is_err());
        files.copy_failed(SyncTarget::Qrz, "away");
        assert!(files.keep_copy(SyncTarget::Lotw, &one, 1).is_err());

        // Another start, with the network off.
        let mut files = LogFiles::open(&log);
        assert_eq!(files.due(Moment::Start), std::slice::from_ref(&path));
        files.load(&path, 3).unwrap();
        let view = files.view(&[], Vec::new(), String::new());
        let shown = &view.files[0];
        assert_eq!((shown.contacts, shown.missing), (Some(1), 1));
        assert_eq!(shown.service, Some(SyncTarget::Qrz));
        assert!(shown.fetched_ms.is_some() && shown.problem.is_none());

        files.forget(&path).unwrap();
        assert!(!path.exists());
        assert!(files.view(&[], Vec::new(), String::new()).files.is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn overlapping_files_count_each_contact_once_and_stay_as_they_are() {
        let dir = folder("overlap");
        let (a, b) = (dir.join("a.adi"), dir.join("b.adi"));
        // One program wrote the same contact down three minutes later.
        let one = format!(
            "x<EOH>\n{}{}<EOR>\n",
            record("K1ABC", "1944", "FT8"),
            record("K1AMXT", "2000", "FT8")
        );
        std::fs::write(&a, &one).unwrap();
        std::fs::write(&b, format!("x<EOH>\n{}", record("k1abc", "1947", "FT8"))).unwrap();
        let mut files = LogFiles::open(&dir.join("log.sqlite"));
        for path in [&a, &b] {
            assert!(files.load(path, 1).is_err(), "not in the list yet");
            let file = LogFile {
                path: path.clone(),
                ..LogFile::default()
            };
            files.keep(file).unwrap();
            files.load(path, 1).unwrap();
        }
        assert_eq!(files.beside(&[]).len(), 2);
        assert_eq!(files.beside(&[qso("K1ABC", "1945")]).len(), 1);
        let view = files.view(&[qso("K1ABC", "1945")], Vec::new(), String::new());
        let counts: Vec<_> = view.files.iter().map(|f| (f.contacts, f.missing)).collect();
        assert_eq!(counts, [(Some(2), 1), (Some(1), 0)]);
        assert_eq!(view.files[0].file.name, "a");

        // It comes back after a restart, unloaded until its moment.
        let mut files = LogFiles::open(&dir.join("log.sqlite"));
        assert_eq!(files.view(&[], Vec::new(), String::new()).files.len(), 2);
        assert!(files.beside(&[]).is_empty());
        files.load(&a, 1).unwrap();
        files.unload(&a);
        files.forget(&a).unwrap();
        assert!(files.beside(&[]).is_empty());
        assert_eq!(std::fs::read_to_string(&a).unwrap(), one);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn modes_match_however_a_program_writes_them() {
        let of = |mode: &str, submode: &str| {
            let mut q = qso("K1ABC", "1944");
            q.mode = Some(fathomlogger_core::Mode::parse(mode));
            q.submode = (!submode.is_empty()).then(|| submode.to_string());
            q
        };
        let known = Known::new(&[of("MFSK", "FT4"), of("SSB", "USB")]);
        assert!(known.has(&of("FT4", "")) && known.has(&of("USB", "")));
        assert!(!known.has(&of("FT8", "")) && !known.has(&of("CW", "")));
    }

    #[test]
    fn a_file_is_read_only_at_the_moments_chosen() {
        let dir = folder("moments");
        let path = dir.join("a.adi");
        std::fs::write(&path, format!("x<EOH>\n{}", record("K1ABC", "1944", "FT8"))).unwrap();
        let mut files = LogFiles::open(&dir.join("log.sqlite"));
        let mut file = LogFile {
            path: path.clone(),
            on_change: true,
            ..LogFile::default()
        };
        files.keep(file.clone()).unwrap();
        assert!(files.due(Moment::Start).is_empty());
        assert!(files.due(Moment::Change).is_empty(), "not loaded");
        files.load(&path, 1).unwrap();
        assert!(files.due(Moment::Change).is_empty(), "nothing new");
        let more = record("K1AMXT", "2000", "FT8");
        std::fs::write(
            &path,
            format!("x<EOH>\n{}{more}", record("K1ABC", "1944", "FT8")),
        )
        .unwrap();
        assert_eq!(files.due(Moment::Change), std::slice::from_ref(&path));
        // Caught while its program writes: the last reading stays.
        std::fs::write(&path, "x<EOH>\n<CALL:50>K1A").unwrap();
        let _ = files.load(&path, 2);
        file.at_start = true;
        file.on_connect = true;
        files.keep(file).unwrap();
        assert_eq!(files.due(Moment::Start).len(), 1);
        assert_eq!(files.due(Moment::Connect).len(), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_backup_goes_on_after_a_restart_and_a_power_cut() {
        let dir = folder("backup");
        let log = dir.join("log.sqlite");
        let mut files = LogFiles::open(&log);
        files.back_up(&[qso("K1ABC", "1944")]);
        assert_eq!(files.backup_problem, None);
        let file = files.backup_file().unwrap();
        // Half a record, as after a power cut.
        let mut out = OpenOptions::new().append(true).open(&file).unwrap();
        out.write_all(b"<CALL:6>K1AMXT <COMMENT:500>abc").unwrap();
        drop(out);
        let mut files = LogFiles::open(&log);
        files.back_up(&[qso("K1AMXT", "2000"), qso("W1AMXY", "2001")]);
        let calls: Vec<_> = read_backup(&file)
            .unwrap()
            .iter()
            .map(|q| q.call.as_str().to_string())
            .collect();
        assert_eq!(calls, ["K1ABC", "K1AMXT", "W1AMXY"]);
        let text = std::fs::read_to_string(&file).unwrap().to_uppercase();
        assert_eq!(text.matches("<EOH>").count(), 1);

        // Another file is never taken for a backup, and a drive that is
        // away is told about.
        std::fs::write(&file, "my notes").unwrap();
        files.back_up(&[qso("K1ABD", "2002")]);
        assert!(files.backup_problem.is_some());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "my notes");
        files.set_backup(true, Some(dir.join("away"))).unwrap();
        files.back_up(&[qso("K1ABD", "2002")]);
        assert!(files.backup_problem.is_some() && !dir.join("away").exists());
        files.set_backup(false, None).unwrap();
        files.back_up(&[qso("K1ABD", "2002")]);
        assert_eq!(files.backup_problem, None);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
