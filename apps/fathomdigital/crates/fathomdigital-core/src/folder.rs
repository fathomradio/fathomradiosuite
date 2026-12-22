use std::path::PathBuf;

/// FathomDigital's own folder among the user's data. The window and the
/// command line keep the same things there.
#[must_use]
pub fn data_dir() -> Option<PathBuf> {
    let dir = |name| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let data = dir("XDG_DATA_HOME")
        .or_else(|| dir("APPDATA"))
        .or_else(|| Some(dir("HOME")?.join(".local").join("share")))?;
    Some(data.join("fathomdigital"))
}
