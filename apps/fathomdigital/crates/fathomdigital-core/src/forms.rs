//! A general message in the layout of ICS form 213, as plain text.
//!
//! The form is a public one from the United States Incident Command System.
//! It is written as labelled lines, so it can be read without any program and
//! sent in any mode that carries text. Reading and writing it sends nothing.
//!
//! ```text
//! ICS 213 GENERAL MESSAGE
//! INCIDENT: FALL EXERCISE
//! TO: SHELTER MANAGER
//! FROM: NET CONTROL
//! SUBJECT: COTS
//! DATE: 2026-10-03
//! TIME: 1805Z
//! MESSAGE:
//! SEND 20 COTS TO THE SCHOOL.
//! END MESSAGE
//! WORDS: 6
//! APPROVED BY: N0CALL
//! ```
//!
//! `WORDS` counts the words between `MESSAGE:` and `END MESSAGE`, so a reader
//! can tell when some were lost on the way.

use std::fmt::Write as _;

use thiserror::Error;

const TITLE: &str = "ICS 213 GENERAL MESSAGE";
const MESSAGE: &str = "MESSAGE:";
const END: &str = "END MESSAGE";
const WORDS: &str = "WORDS";

/// The one-line fields before the message, then those after it. The first
/// word of each pair is what the command line calls it.
pub const FIELDS: [(&str, &str); 7] = [
    ("incident", "INCIDENT"),
    ("to", "TO"),
    ("from", "FROM"),
    ("subject", "SUBJECT"),
    ("date", "DATE"),
    ("time", "TIME"),
    ("approved", "APPROVED BY"),
];
/// Fields that may be left empty.
const OPTIONAL: [&str; 2] = ["incident", "approved"];
/// How many of [`FIELDS`] come before the message.
const BEFORE: usize = 6;

/// A form that is not whole.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum FormError {
    #[error("{0} is not a field; use incident, to, from, subject, date, time or approved")]
    Field(String),
    #[error("{0} has no value")]
    Missing(&'static str),
    #[error("{0} must fit on one line")]
    Lines(&'static str),
    #[error("the message is empty")]
    Empty,
    #[error("the message has a line that reads END MESSAGE")]
    End,
    #[error("there is no ICS 213 form in this text")]
    NoForm,
    #[error("the form stops before END MESSAGE")]
    CutOff,
}

/// One general message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GeneralMessage {
    values: [String; FIELDS.len()],
    pub message: String,
}

/// A form that was read, and how many words it should have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadForm {
    pub form: GeneralMessage,
    /// The sender's count, when it arrived and does not match.
    pub words_expected: Option<usize>,
}

impl GeneralMessage {
    /// Set the field the command line calls `name`.
    ///
    /// # Errors
    ///
    /// There is no such field, or `value` is more than one line.
    pub fn set(&mut self, name: &str, value: &str) -> Result<(), FormError> {
        let at = FIELDS.iter().position(|(field, _)| *field == name);
        let at = at.ok_or_else(|| FormError::Field(name.into()))?;
        let value = value.trim();
        if value.contains(['\r', '\n']) {
            return Err(FormError::Lines(FIELDS[at].1));
        }
        self.values[at] = value.into();
        Ok(())
    }

    /// The field the command line calls `name`. Empty when it is not set.
    #[must_use]
    pub fn get(&self, name: &str) -> &str {
        let at = FIELDS.iter().position(|(field, _)| *field == name);
        at.map_or("", |at| &self.values[at])
    }

    /// Words in the message.
    #[must_use]
    pub fn words(&self) -> usize {
        self.message.split_whitespace().count()
    }

    /// The form as text.
    ///
    /// # Errors
    ///
    /// A field that is needed has no value, or the message cannot be told
    /// from the rest of the form.
    pub fn to_text(&self) -> Result<String, FormError> {
        let mut out = format!("{TITLE}\n");
        for (at, (name, label)) in FIELDS.iter().enumerate() {
            if at == BEFORE {
                self.message_to(&mut out)?;
            }
            let value = &self.values[at];
            if !value.is_empty() {
                let _ = writeln!(out, "{label}: {value}");
            } else if !OPTIONAL.contains(name) {
                return Err(FormError::Missing(label));
            }
        }
        Ok(out)
    }

    fn message_to(&self, out: &mut String) -> Result<(), FormError> {
        let message = self.message.trim();
        if message.is_empty() {
            return Err(FormError::Empty);
        }
        if message.lines().any(is_end) {
            return Err(FormError::End);
        }
        let _ = writeln!(out, "{MESSAGE}");
        for line in message.lines() {
            let _ = writeln!(out, "{}", line.trim_end());
        }
        let _ = writeln!(out, "{END}\n{WORDS}: {}", self.words());
        Ok(())
    }

    /// The first form in `text`, which may have other text around it. Capital
    /// and small letters are the same in labels, as some modes send capitals
    /// only.
    ///
    /// # Errors
    ///
    /// There is no form, or it is cut off.
    pub fn read(text: &str) -> Result<ReadForm, FormError> {
        let mut lines = text.lines().map(str::trim);
        lines
            .find(|line| line.eq_ignore_ascii_case(TITLE))
            .ok_or(FormError::NoForm)?;
        let mut form = Self::default();
        loop {
            let line = lines.next().ok_or(FormError::CutOff)?;
            if line.eq_ignore_ascii_case(MESSAGE) {
                break;
            }
            form.read_field(line);
        }
        loop {
            let line = lines.next().ok_or(FormError::CutOff)?;
            if is_end(line) {
                break;
            }
            form.message.push_str(line);
            form.message.push('\n');
        }
        form.message = form.message.trim().into();
        let mut count = None;
        // Only these two follow the message. Anything else is not the form's.
        for line in lines {
            match line.split_once(':') {
                Some((label, value)) if label.eq_ignore_ascii_case(WORDS) => {
                    count = value.trim().parse().ok();
                }
                Some((label, _)) if label.eq_ignore_ascii_case(FIELDS[BEFORE].1) => {
                    form.read_field(line);
                }
                _ if line.is_empty() => {}
                _ => break,
            }
        }
        let words_expected = count.filter(|count| *count != form.words());
        Ok(ReadForm {
            form,
            words_expected,
        })
    }

    /// Take in `LABEL: value`, when it is one. The first of each counts.
    fn read_field(&mut self, line: &str) {
        let Some((label, value)) = line.split_once(':') else {
            return;
        };
        let at = FIELDS
            .iter()
            .position(|(_, known)| known.eq_ignore_ascii_case(label.trim()));
        let Some(at) = at else {
            return;
        };
        if self.values[at].is_empty() {
            self.values[at] = value.trim().into();
        }
    }
}

fn is_end(line: &str) -> bool {
    line.trim().eq_ignore_ascii_case(END)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> GeneralMessage {
        let mut form = GeneralMessage::default();
        for (name, value) in [
            ("incident", "FALL EXERCISE"),
            ("to", "SHELTER MANAGER"),
            ("from", "NET CONTROL"),
            ("subject", "COTS"),
            ("date", "2026-10-03"),
            ("time", "1805Z"),
            ("approved", "N0CALL"),
        ] {
            form.set(name, value).unwrap();
        }
        form.message = "SEND 20 COTS TO THE SCHOOL.\n\nTO: THE GYM DOOR".into();
        form
    }

    #[test]
    fn a_form_reads_back_as_it_was_written() {
        let text = sample().to_text().unwrap();
        assert!(text.starts_with(
            "ICS 213 GENERAL MESSAGE\nINCIDENT: FALL EXERCISE\nTO: SHELTER MANAGER\n"
        ));
        assert!(text.ends_with("END MESSAGE\nWORDS: 10\nAPPROVED BY: N0CALL\n"));
        // Other text around it, small letters, and line ends as RTTY sends them.
        let around = format!("QST DE N0CALL\n\n{text}\nTO: ANYONE ELSE\nWORDS: 1");
        for text in [
            around.replace('\n', "\r\n"),
            around.to_lowercase().to_uppercase(),
        ] {
            let read = GeneralMessage::read(&text).unwrap();
            assert_eq!(read.form, sample());
            assert_eq!(read.words_expected, None);
        }
    }

    #[test]
    fn lost_words_and_a_cut_off_form_are_noticed() {
        let text = sample().to_text().unwrap();
        let read = GeneralMessage::read(&text.replace("20 COTS ", "")).unwrap();
        assert_eq!((read.form.words(), read.words_expected), (8, Some(10)));
        let end = text.find("END MESSAGE").unwrap();
        for (text, why) in [
            (&text[..end], FormError::CutOff),
            (&text[..40], FormError::CutOff),
            ("CQ CQ DE N0CALL", FormError::NoForm),
        ] {
            assert_eq!(GeneralMessage::read(text), Err(why));
        }
    }

    #[test]
    fn a_form_with_a_hole_in_it_is_not_written() {
        let mut form = sample();
        form.set("to", " ").unwrap();
        assert_eq!(form.to_text(), Err(FormError::Missing("TO")));
        let mut form = sample();
        form.message = " \n".into();
        assert_eq!(form.to_text(), Err(FormError::Empty));
        form.message = "ONE\nend message\nTWO".into();
        assert_eq!(form.to_text(), Err(FormError::End));
        assert_eq!(form.set("from", "A\nB"), Err(FormError::Lines("FROM")));
        assert!(matches!(form.set("reply", "A"), Err(FormError::Field(_))));
        // The two that may be empty are left out.
        let mut form = sample();
        form.set("incident", "").unwrap();
        form.set("approved", "").unwrap();
        let text = form.to_text().unwrap();
        assert!(!text.contains("INCIDENT") && !text.contains("APPROVED"));
        assert_eq!(GeneralMessage::read(&text).unwrap().form, form);
    }
}
