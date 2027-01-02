//! `--save FILE`: received and sent text, kept in a file the operator names.
//!
//! Off unless asked for. Each line starts with the time in UTC and `rx` or
//! `tx`. Text is only ever added to the file, as it comes, so nothing is lost
//! when a command is stopped. Two commands can write to one file at once.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::time::{Duration, Instant};

use crate::packet::{now_ms, utc};

/// A line this long ends at the next space, or anyway a little later.
const LINE: usize = 60;
const LONGEST_LINE: usize = 72;
/// Text after a pause this long starts a new line, with its own time.
const PAUSE: Duration = Duration::from_secs(10);

/// Take `--save FILE` out of `args`.
pub(crate) fn take(args: &[String]) -> Result<(Option<String>, Vec<String>), String> {
    let mut rest = args.to_vec();
    let Some(at) = rest.iter().position(|arg| arg == "--save") else {
        return Ok((None, rest));
    };
    rest.remove(at);
    if rest.get(at).is_none_or(|name| name.starts_with("--")) {
        return Err("--save needs a file".into());
    }
    let name = rest.remove(at);
    Ok((Some(name), rest))
}

/// A file that text is added to.
pub(crate) struct Capture {
    name: String,
    file: File,
    way: &'static str,
    /// Length of the line being written, when there is one.
    line: Option<usize>,
    /// The file ends in text of this command, without a line end.
    open: bool,
    /// Where this command's text ended in the file.
    end: u64,
    last: Instant,
}

impl Capture {
    /// Add to `name`, or start it. `way` is `rx` or `tx`.
    pub(crate) fn open(name: &str, way: &'static str) -> Result<Self, String> {
        let file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(name)
            .map_err(|e| format!("{name}: {e}"))?;
        Ok(Self {
            name: name.into(),
            file,
            way,
            line: None,
            open: false,
            end: 0,
            last: Instant::now(),
        })
    }

    /// Add text.
    pub(crate) fn add(&mut self, text: &str) -> Result<(), String> {
        if text.is_empty() {
            return Ok(());
        }
        self.write(text).map_err(|e| format!("{}: {e}", self.name))
    }

    fn write(&mut self, text: &str) -> io::Result<()> {
        self.file.lock()?;
        let result = self.write_locked(text);
        self.file.unlock()?;
        result
    }

    fn write_locked(&mut self, text: &str) -> io::Result<()> {
        let end = self.file.metadata()?.len();
        if end != self.end || self.last.elapsed() >= PAUSE {
            self.line = None;
        }
        // A line that is not ours, or that a pause ended, is still open.
        let mut open = self.line.is_some();
        if !open && end > 0 {
            let mut last = [0];
            self.file.seek(SeekFrom::Start(end - 1))?;
            self.file.read_exact(&mut last)?;
            open = last != *b"\n";
        }
        let mut add = String::new();
        for ch in text.chars() {
            let long = self
                .line
                .is_some_and(|n| n >= LONGEST_LINE || n >= LINE && ch == ' ');
            if long || matches!(ch, '\r' | '\n') {
                self.line = None;
            }
            if ch.is_control() && ch != '\t' || self.line.is_none() && ch == ' ' {
                continue;
            }
            let length = match self.line {
                Some(length) => length,
                None => {
                    if open {
                        add.push('\n');
                    }
                    add.push_str(&format!("{}\t{}\t", utc(now_ms()), self.way));
                    open = true;
                    0
                }
            };
            add.push(ch);
            self.line = Some(length + 1);
        }
        self.file.write_all(add.as_bytes())?;
        self.end = end + add.len() as u64;
        self.open |= !add.is_empty();
        self.last = Instant::now();
        Ok(())
    }

    /// End the line.
    pub(crate) fn finish(&mut self) -> Result<(), String> {
        self.line = None;
        if !std::mem::take(&mut self.open) {
            return Ok(());
        }
        // Another command that wrote since then has ended it already.
        let end = self.file.metadata().map_err(|e| e.to_string())?.len();
        if end == self.end {
            self.file
                .write_all(b"\n")
                .map_err(|e| format!("{}: {e}", self.name))?;
            self.end += 1;
        }
        Ok(())
    }
}

/// An output whose text is also saved.
pub(crate) struct Tee<'a> {
    pub(crate) out: &'a mut dyn Write,
    pub(crate) capture: Capture,
}

impl Write for Tee<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.write_all(bytes)?;
        Ok(bytes.len())
    }

    // The readers write whole pieces of text at a time.
    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.capture
            .add(&String::from_utf8_lossy(bytes))
            .map_err(io::Error::other)?;
        self.out.write_all(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("fathomdigital-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The lines without their times, after checking those.
    fn lines(file: &str) -> Vec<String> {
        let text = std::fs::read_to_string(file).unwrap();
        text.lines()
            .map(|line| {
                let (time, rest) = line.split_once('\t').unwrap();
                assert!(time.len() == 23 && time.ends_with(" UTC"), "{line}");
                rest.replace('\t', " ")
            })
            .collect()
    }

    #[test]
    fn text_is_added_line_by_line_and_two_commands_can_share_a_file() {
        let dir = folder("capture");
        let name = dir.join("log.txt").display().to_string();
        let mut heard = Capture::open(&name, "rx").unwrap();
        for part in ["CQ DE", " N0CALL", "\r\n\r\n\u{7} FN31", " K"] {
            heard.add(part).unwrap();
        }
        // Nothing waits in memory.
        assert_eq!(lines(&name), ["rx CQ DE N0CALL", "rx FN31 K"]);
        let mut sent = Capture::open(&name, "tx").unwrap();
        sent.add("N0CALL DE N0CALL\r\n").unwrap();
        heard.add("73").unwrap();
        sent.finish().unwrap();
        heard.finish().unwrap();
        drop(heard);
        // A later command adds to what is there.
        let mut heard = Capture::open(&name, "rx").unwrap();
        heard.add(&"N0CALL ".repeat(10)).unwrap();
        heard.add(&"X".repeat(80)).unwrap();
        heard.finish().unwrap();
        let got = lines(&name);
        assert_eq!(got[2..4], ["tx N0CALL DE N0CALL", "rx 73"]);
        assert_eq!(got[4], format!("rx {}", "N0CALL ".repeat(9).trim_end()));
        assert_eq!(got.len(), 7);
        assert!(std::fs::read_to_string(&name).unwrap().ends_with("X\n"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_option_needs_a_file() {
        let args = |list: &[&str]| list.iter().map(ToString::to_string).collect::<Vec<_>>();
        let (name, rest) = take(&args(&["--find", "--save", "a.txt", "psk"])).unwrap();
        assert_eq!(
            (name.as_deref(), rest),
            (Some("a.txt"), args(&["--find", "psk"]))
        );
        assert!(take(&args(&["--save"])).is_err());
        assert!(take(&args(&["--save", "--find"])).is_err());
    }
}
