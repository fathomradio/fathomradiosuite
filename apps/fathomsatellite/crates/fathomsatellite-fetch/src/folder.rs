//! Shows the app's own data folder in the system's file manager.

use std::path::Path;
use std::process::{Command, Stdio};

/// The program that opens a folder on this system.
const OPENER: &str = if cfg!(windows) {
    "explorer"
} else if cfg!(target_os = "macos") {
    "open"
} else {
    "xdg-open"
};

pub fn show(folder: &Path) -> Result<(), String> {
    show_with(OPENER, folder)
}

fn show_with(opener: &str, folder: &Path) -> Result<(), String> {
    // The whole path, so that no name can be read as an option.
    let folder = folder.canonicalize().map_err(|e| e.to_string())?;
    let mut child = Command::new(opener)
        .arg(&folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{opener}: {e}"))?;
    // It may stay for as long as the folder is shown.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_folder_or_program_is_told() {
        let here = Path::new(".");
        assert!(show_with("fathom-no-such-program", here)
            .unwrap_err()
            .starts_with("fathom-no-such-program: "));
        assert!(show_with("fathom-no-such-program", Path::new("no such folder")).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn the_folder_is_the_only_thing_the_program_gets() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("fathomsatellite-show-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = dir.join("opener");
        // Written whole under another name, then renamed.
        let text = "#!/bin/sh\necho \"$# $1\" > \"$1/new\" && mv \"$1/new\" \"$1/said\"\n";
        std::fs::write(&script, text).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).unwrap();
        show_with(script.to_str().unwrap(), &dir).unwrap();
        let said = dir.join("said");
        for _ in 0..500 {
            if said.exists() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let whole = dir.canonicalize().unwrap();
        assert_eq!(
            std::fs::read_to_string(said).unwrap(),
            format!("1 {}\n", whole.display())
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
