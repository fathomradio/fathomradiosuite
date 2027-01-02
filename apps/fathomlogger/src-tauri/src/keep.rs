//! Writing a file that is there already, such as the settings beside the
//! logbook: whole or not at all. A full disk or a power cut while it is
//! written leaves the one before.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::Path;

pub fn write(file: &Path, text: impl AsRef<[u8]>) -> std::io::Result<()> {
    let mut partial = OsString::from(file);
    partial.push(".partial");
    let written = std::fs::File::create(&partial)
        .and_then(|mut to| {
            to.write_all(text.as_ref())?;
            to.sync_all()
        })
        .and_then(|()| std::fs::rename(&partial, file));
    if written.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    written
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_file_is_replaced_whole_or_left_as_it_was() {
        let folder = std::env::temp_dir().join(format!("fathomlogger-keep-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("logbook.relay.json");
        super::write(&file, "one").unwrap();
        super::write(&file, "two").unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        // Nothing can be written beside it, as on a full disk.
        std::fs::create_dir(folder.join("logbook.relay.json.partial")).unwrap();
        assert!(super::write(&file, "three").is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"two");
        let _ = std::fs::remove_dir_all(folder);
    }
}
