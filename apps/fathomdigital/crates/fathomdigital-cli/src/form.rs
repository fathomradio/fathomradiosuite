//! `fathomdigital form`: a general message on ICS form 213, as text. Nothing
//! here transmits.

use std::fs;
use std::io::Write;

use fathomdigital_core::forms::{FormError, GeneralMessage, FIELDS};

use crate::keyboard::io_err;
use crate::packet::{now_ms, utc};

pub const USAGE: &str = "\
usage: fathomdigital form new --to TEXT --from TEXT --subject TEXT --message TEXT
       [--incident TEXT] [--approved TEXT] [--date YYYY-MM-DD] [--time HHMMZ] [--out FILE]
       fathomdigital form read FILE
";

/// `form COMMAND`.
pub fn run(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    match args {
        [new, rest @ ..] if new == "new" => write(rest, out),
        [read, file] if read == "read" => show(file, out),
        _ => Err(USAGE.into()),
    }
}

fn write(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    let mut form = GeneralMessage::default();
    let now = utc(now_ms());
    form.set("date", &now[..10]).map_err(why)?;
    let time = format!("{}{}Z", &now[11..13], &now[14..16]);
    form.set("time", &time).map_err(why)?;
    let mut file = None;
    for pair in args.chunks(2) {
        let [name, value] = pair else {
            return Err(USAGE.into());
        };
        match name.strip_prefix("--").ok_or(USAGE)? {
            "message" => form.message.clone_from(value),
            "out" => file = Some(value),
            name => form.set(name, value).map_err(why)?,
        }
    }
    let text = form.to_text().map_err(why)?;
    let Some(file) = file else {
        return out.write_all(text.as_bytes()).map_err(io_err);
    };
    // An existing file is left alone.
    fs::File::create_new(file)
        .and_then(|mut target| target.write_all(text.as_bytes()))
        .map_err(|e| format!("{file}: {e}"))?;
    writeln!(out, "wrote {file}; nothing was sent").map_err(io_err)
}

fn show(file: &str, out: &mut dyn Write) -> Result<(), String> {
    let read = GeneralMessage::read(&text_of(file)?).map_err(why)?;
    for (name, label) in FIELDS {
        let value = read.form.get(name);
        if !value.is_empty() {
            writeln!(out, "{}\t{value}", label.to_lowercase()).map_err(io_err)?;
        }
    }
    for line in read.form.message.lines() {
        writeln!(out, "message\t{line}").map_err(io_err)?;
    }
    if let Some(expected) = read.words_expected {
        writeln!(
            out,
            "warning\tthe message has {} words and was sent with {expected}",
            read.form.words()
        )
        .map_err(io_err)?;
    }
    Ok(())
}

/// The form in `file` as text to send. It must be whole.
pub(crate) fn to_send(file: &str) -> Result<String, String> {
    let read = GeneralMessage::read(&text_of(file)?).map_err(why)?;
    if read.words_expected.is_some() {
        return Err(format!("{file}: the message does not match its word count"));
    }
    read.form.to_text().map_err(why)
}

/// Text saved with `--save` has a time in front of each line. It is left out.
fn text_of(file: &str) -> Result<String, String> {
    let text = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let line = |line: &str| match line.split_once(" UTC\trx\t") {
        Some((_, text)) => format!("{text}\n"),
        None => format!("{line}\n"),
    };
    Ok(text.lines().map(line).collect())
}

fn why(error: FormError) -> String {
    error.to_string()
}
