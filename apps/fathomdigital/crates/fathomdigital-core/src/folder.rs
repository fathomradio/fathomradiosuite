use std::path::PathBuf;
use std::sync::OnceLock;

use fathom_instance::Instance;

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
    Some(instance().folder(&data.join("fathomdigital")))
}

static INSTANCE: OnceLock<Instance> = OnceLock::new();

/// Make this program the instance the operator named. Do it before anything
/// else asks for [`data_dir`].
///
/// # Errors
///
/// Something asked already.
pub fn be_instance(instance: Instance) -> Result<(), String> {
    INSTANCE
        .set(instance)
        .map_err(|_| "the instance is chosen already".into())
}

/// Which of several running copies this is.
#[must_use]
pub fn instance() -> &'static Instance {
    INSTANCE.get_or_init(Instance::default)
}
