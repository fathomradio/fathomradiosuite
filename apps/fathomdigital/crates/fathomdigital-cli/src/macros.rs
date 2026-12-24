//! `fathomdigital macro`: saved messages for `send --macro`. Nothing here
//! transmits.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;

use fathomdigital_core::macros::Macros;
use fathomdigital_core::store::Store;

use crate::keyboard::io_err;
use crate::packet::now_ms;

pub const USAGE: &str = "\
usage: fathomdigital macro list
       fathomdigital macro set mycall|mygrid|myname|myexchange VALUE
       fathomdigital macro save NAME TEXT
       fathomdigital macro remove NAME
       fathomdigital macro show NAME [--with FIELD=VALUE]...
       every macro command takes [--macros MACROS.json]
";

/// `--with` and `--macros`, which `macro` and `send` share.
#[derive(Default)]
pub(crate) struct Fields {
    given: BTreeMap<String, String>,
    file: Option<PathBuf>,
}

impl Fields {
    /// Take the shared options out of `args`.
    pub(crate) fn take(args: &[String]) -> Result<(Self, Vec<String>), String> {
        let (mut fields, mut rest) = (Self::default(), Vec::new());
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--with" => {
                    let pair = args.next().and_then(|pair| pair.split_once('='));
                    let (field, value) = pair.ok_or("--with needs FIELD=VALUE")?;
                    fields.given.insert(field.into(), value.into());
                }
                "--macros" => {
                    fields.file = Some(args.next().ok_or("--macros needs a file")?.into());
                }
                _ => rest.push(arg.clone()),
            }
        }
        Ok((fields, rest))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.given.is_empty() && self.file.is_none()
    }

    fn store(&self) -> Result<Store<Macros>, String> {
        Store::new(self.file.clone(), "macros.json")
    }

    /// Macro `name`, filled in as of now.
    pub(crate) fn fill(&self, name: &str) -> Result<String, String> {
        let minutes = now_ms().div_euclid(60_000).rem_euclid(24 * 60) as u32;
        self.store()?
            .read()?
            .fill(name, &self.given, minutes)
            .map_err(|e| e.to_string())
    }
}

/// `macro COMMAND`.
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let (fields, rest) = Fields::take(args)?;
    let store = fields.store()?;
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["list"] => {
            let macros = store.read()?;
            for (name, text) in macros.station.iter().chain(&macros.texts) {
                writeln!(out, "{name}\t{text}").map_err(io_err)?;
            }
            Ok(())
        }
        ["set", field, value] => store.change(|macros| macros.set(field, value)),
        ["save", name, text] => store.change(|macros| macros.save(name, text)),
        ["remove", name] => store.change(|macros| {
            let removed = macros.texts.remove(*name);
            removed
                .map(|_| ())
                .ok_or(format!("there is no macro {name}"))
        }),
        ["show", name] => writeln!(out, "{}", fields.fill(name)?).map_err(io_err),
        _ => Err(USAGE.into()),
    }
}
