//! `fathomdigital ssdv`, and `--pictures` of `packet`: pictures that come in
//! packets, written as JPEG files. Receive only.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use fathomdigital_modes::ssdv::{packets, Album, Packet, Picture};

use crate::keyboard::io_err;

pub const USAGE: &str = "\
usage: fathomdigital ssdv FILE FOLDER
       FILE has SSDV packets as bytes. Each picture is written to FOLDER.
";

/// Writes each picture again whenever it has one packet more. A file that was
/// there before is left alone.
pub(crate) struct Keeper {
    folder: PathBuf,
    album: Album,
    files: HashMap<u32, PathBuf>,
}

impl Keeper {
    pub(crate) fn new(folder: &Path) -> Self {
        Self {
            folder: folder.into(),
            album: Album::default(),
            files: HashMap::new(),
        }
    }

    /// Look for packets in `bytes`, and say what they brought.
    pub(crate) fn add(
        &mut self,
        bytes: &[u8],
        at_ms: i64,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        for packet in packets(bytes) {
            self.keep(packet, at_ms, out)?;
        }
        Ok(())
    }

    /// The same for a packet that was read already.
    pub(crate) fn keep(
        &mut self,
        packet: Packet,
        at_ms: i64,
        out: &mut dyn Write,
    ) -> Result<(), String> {
        let Some((key, picture)) = self.album.add(packet, at_ms) else {
            return Ok(());
        };
        let file = match self.files.get(&key) {
            Some(file) => file.clone(),
            None => {
                let file = new_file(&self.folder, picture)?;
                self.files.insert(key, file.clone());
                file
            }
        };
        fs::write(&file, picture.jpeg()).map_err(|e| format!("{}: {e}", file.display()))?;
        writeln!(out, "{}: {}", file.display(), about(picture)).map_err(io_err)
    }
}

/// An empty file with a name that nothing had.
fn new_file(folder: &Path, picture: &Picture) -> Result<PathBuf, String> {
    let call = picture.call().replace('?', "_");
    for n in 1..1_000 {
        let again = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let file = folder.join(format!("ssdv-{call}-{}{again}.jpg", picture.number()));
        match fs::File::create_new(&file) {
            Ok(_) => return Ok(file),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(format!("{}: {e}", file.display())),
        }
    }
    Err(format!("{} is full of such pictures", folder.display()))
}

fn about(picture: &Picture) -> String {
    let (width, height) = picture.size();
    let end = if picture.ended() {
        ""
    } else {
        ", the end did not come yet"
    };
    format!(
        "{width} by {height}, {} packets, {} missing{end}",
        picture.heard(),
        picture.missing()
    )
}

/// `ssdv FILE FOLDER`.
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let [file, folder] = args else {
        return Err(USAGE.into());
    };
    let bytes = fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let mut keeper = Keeper::new(Path::new(folder));
    keeper.add(&bytes, 0, out)?;
    if keeper.files.is_empty() {
        return Err(format!("{file}: no SSDV packet was found"));
    }
    Ok(())
}
