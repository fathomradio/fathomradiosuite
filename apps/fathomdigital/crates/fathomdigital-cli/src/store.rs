//! A small JSON file in the user's data folder.

use std::fs::{self, File};
use std::io::{self, Write};
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::Serialize;

/// One saved value. Each change is a read and a write under one lock, so two
/// commands can run at once.
pub(crate) struct Store<T> {
    file: PathBuf,
    kind: PhantomData<T>,
}

impl<T: Default + Serialize + DeserializeOwned> Store<T> {
    /// `file`, or `name` in the user's data folder.
    pub(crate) fn new(file: Option<PathBuf>, name: &str) -> Result<Self, String> {
        let file = file
            .or_else(|| Some(data_dir()?.join("fathomdigital").join(name)))
            .ok_or("no home directory; name the file with --file")?;
        Ok(Self {
            file,
            kind: PhantomData,
        })
    }

    /// What is saved, or the empty value when nothing is.
    pub(crate) fn read(&self) -> Result<T, String> {
        match fs::read(&self.file) {
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|e| format!("{} cannot be read: {e}", self.file.display())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(self.why(&e)),
        }
    }

    /// Change the value and save it. Nothing is saved when `change` fails.
    pub(crate) fn change<R, E: ToString>(
        &self,
        change: impl FnOnce(&mut T) -> Result<R, E>,
    ) -> Result<R, String> {
        if let Some(dir) = self.file.parent().filter(|dir| *dir != Path::new("")) {
            fs::create_dir_all(dir).map_err(|e| self.why(&e))?;
        }
        let lock = File::create(self.beside("lock")).map_err(|e| self.why(&e))?;
        lock.lock().map_err(|e| self.why(&e))?;
        let mut value = self.read()?;
        let result = change(&mut value).map_err(|e| e.to_string())?;
        // A whole new file replaces the old one, so a crash leaves one of them.
        let fresh = self.beside("new");
        let bytes = serde_json::to_vec_pretty(&value).map_err(|e| e.to_string())?;
        File::create(&fresh)
            .and_then(|mut file| {
                file.write_all(&bytes)?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&fresh, &self.file))
            .map_err(|e| self.why(&e))?;
        Ok(result)
    }

    fn beside(&self, extension: &str) -> PathBuf {
        let mut name = self.file.clone().into_os_string();
        name.push(".");
        name.push(extension);
        name.into()
    }

    fn why(&self, error: &io::Error) -> String {
        format!("{}: {error}", self.file.display())
    }
}

pub(crate) fn data_dir() -> Option<PathBuf> {
    let dir = |name| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    dir("XDG_DATA_HOME")
        .or_else(|| dir("APPDATA"))
        .or_else(|| Some(dir("HOME")?.join(".local").join("share")))
}
