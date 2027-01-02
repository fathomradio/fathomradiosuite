//! An offline inbox and outbox for APRS messages.
//!
//! From "APRS Protocol Reference", version 1.0.1, chapter 14: an addressee
//! padded to nine characters, up to 67 characters of text, and an optional
//! message number of up to five characters that the addressee quotes in an
//! acknowledgement or a rejection.
//!
//! The mailbox only keeps records and says what bytes to send. It never sends,
//! and it never asks for a message to be sent again: each transmission is one
//! operator action. A message is marked as being sent before its bytes leave,
//! so one that was cut off is not repeated by mistake.

use serde::{Deserialize, Serialize};

use super::{Address, Aprs, Frame, Message, Report};

/// Longest message text.
pub const MAX_TEXT: usize = 67;
/// Message numbers wrap here. Five digits is the longest number.
const MAX_NUMBER: u32 = 99_999;
/// Destination address of frames this app makes: `APZ` is the prefix the
/// reference sets aside for experimental software.
const DESTINATION: &str = "APZ001";
/// A sent message with no answer for this long has expired.
pub const ANSWER_WINDOW_MS: i64 = 10 * 60 * 1000;
/// The same text without a number, from the same station, is one message when
/// it comes again within this time.
const REPEAT_WINDOW_MS: i64 = 30 * 60 * 1000;

/// Why a message cannot be written or sent.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum MailError {
    #[error("{0} is not a callsign with an optional SSID")]
    Address(String),
    #[error("a message is 1 to {MAX_TEXT} plain characters, without | ~ {{")]
    Text,
    #[error("there is no message {0}")]
    Unknown(u32),
    #[error("message {0} was already acknowledged")]
    Finished(u32),
    #[error("message {0} asks for no acknowledgement")]
    NoNumber(u32),
}

/// Where an outgoing message is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    /// Written down. Nothing has been sent.
    Queued,
    /// Its bytes were being handed over. Left like this only when that was
    /// cut off, so it may or may not have gone out.
    Sending { at_ms: i64 },
    /// Handed to the TNC, waiting for an answer.
    Sent { at_ms: i64 },
    /// The addressee confirmed it.
    Acknowledged { at_ms: i64 },
    /// No answer came in time.
    Expired { at_ms: i64 },
    /// The addressee rejected it, or it could not be handed over.
    Failed { at_ms: i64, why: String },
}

/// A message to another station.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outgoing {
    /// Also the message number on the air.
    pub number: u32,
    pub to: String,
    /// Call the message was sent under. Answers have to come to it.
    pub from: Option<String>,
    pub text: String,
    /// Times it was handed over.
    pub transmissions: u32,
    /// When it was handed over first. Numbers are used again, and this is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_sent_ms: Option<i64>,
    #[serde(flatten)]
    pub state: State,
}

/// A message for this station.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Incoming {
    /// Number in this mailbox.
    pub number: u32,
    pub from: String,
    pub to: String,
    pub text: String,
    /// The number to quote in an acknowledgement, when the sender wants one.
    pub id: Option<String>,
    pub first_heard_ms: i64,
    pub last_heard_ms: i64,
    /// Times the operator acknowledged it.
    pub acknowledged: u32,
}

/// What a received frame changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// A new message, by its number in the inbox.
    New(u32),
    /// A message already in the inbox was sent again. The sender may not have
    /// heard the acknowledgement.
    Again(u32),
    /// An outgoing message was acknowledged.
    Acknowledged(u32),
    /// An outgoing message was rejected.
    Rejected(u32),
}

/// The inbox and the outbox.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mailbox {
    pub outbox: Vec<Outgoing>,
    pub inbox: Vec<Incoming>,
    last_out: u32,
    last_in: u32,
}

impl Mailbox {
    /// Write a message down. Returns its number.
    ///
    /// # Errors
    ///
    /// The address or the text cannot be sent.
    pub fn queue(&mut self, to: &str, text: &str) -> Result<u32, MailError> {
        let to = station(to)?;
        let text = text.trim();
        // The reference keeps | and ~ for telemetry and { for the number.
        let plain = |c: char| matches!(c, ' '..='z' | '}');
        if text.is_empty()
            || text.len() > MAX_TEXT
            || !text.chars().all(plain)
            || text.contains('{')
        {
            return Err(MailError::Text);
        }
        self.last_out = self.last_out % MAX_NUMBER + 1;
        self.outbox.push(Outgoing {
            number: self.last_out,
            to,
            from: None,
            text: text.into(),
            transmissions: 0,
            first_sent_ms: None,
            state: State::Queued,
        });
        Ok(self.last_out)
    }

    /// Mark message `number` as being sent and return its frame. Save the
    /// mailbox before the frame leaves, then report with [`handed_over`](Self::handed_over).
    ///
    /// # Errors
    ///
    /// There is no such message, it was acknowledged, or an address is wrong.
    pub fn start(
        &mut self,
        number: u32,
        from: &str,
        path: &[&str],
        now_ms: i64,
    ) -> Result<Frame, MailError> {
        let from = station(from)?;
        let message = self.outgoing(number)?;
        if matches!(message.state, State::Acknowledged { .. }) {
            return Err(MailError::Finished(number));
        }
        let info = format!(":{:<9}:{}{{{number}", message.to, message.text);
        let frame = frame(&from, path, &info)?;
        message.from = Some(from);
        message.transmissions += 1;
        message.first_sent_ms.get_or_insert(now_ms);
        message.state = State::Sending { at_ms: now_ms };
        Ok(frame)
    }

    /// Record whether the frame from [`start`](Self::start) reached the TNC.
    ///
    /// # Errors
    ///
    /// There is no such message.
    pub fn handed_over(
        &mut self,
        number: u32,
        result: Result<(), String>,
        now_ms: i64,
    ) -> Result<(), MailError> {
        let message = self.outgoing(number)?;
        // An answer may have come first.
        if matches!(message.state, State::Sending { .. }) {
            message.state = match result {
                Ok(()) => State::Sent { at_ms: now_ms },
                Err(why) => State::Failed { at_ms: now_ms, why },
            };
        }
        Ok(())
    }

    /// The acknowledgement of incoming message `number`. Counting it is the
    /// caller's job, with [`acknowledged`](Self::acknowledged).
    ///
    /// # Errors
    ///
    /// There is no such message or its sender wants no acknowledgement.
    pub fn acknowledgement(&self, number: u32, path: &[&str]) -> Result<Frame, MailError> {
        let message = self
            .inbox
            .iter()
            .find(|message| message.number == number)
            .ok_or(MailError::Unknown(number))?;
        let id = message.id.as_ref().ok_or(MailError::NoNumber(number))?;
        frame(&message.to, path, &format!(":{:<9}:ack{id}", message.from))
    }

    /// Count an acknowledgement that was handed to the TNC.
    pub fn acknowledged(&mut self, number: u32) {
        if let Some(message) = self.inbox.iter_mut().find(|m| m.number == number) {
            message.acknowledged += 1;
        }
    }

    /// Take in a received frame. `call` is this station, SSID included.
    pub fn receive(&mut self, report: &Report, call: &str) -> Option<Change> {
        let Some((source, Aprs::Message(message))) = report.said() else {
            return None;
        };
        let now = report.heard_at_ms;
        match message {
            Message::Text { to, text, id } if same(to, call) => {
                let known = self.inbox.iter_mut().find(|known| {
                    known.from == source
                        && known.text == *text
                        && known.id == *id
                        && (id.is_some() || now - known.last_heard_ms <= REPEAT_WINDOW_MS)
                });
                if let Some(known) = known {
                    known.last_heard_ms = now;
                    // Another digipeater's copy is not the sender trying again.
                    return (!report.duplicate).then_some(Change::Again(known.number));
                }
                self.last_in += 1;
                self.inbox.push(Incoming {
                    number: self.last_in,
                    from: source,
                    to: to.clone(),
                    text: text.clone(),
                    id: id.clone(),
                    first_heard_ms: now,
                    last_heard_ms: now,
                    acknowledged: 0,
                });
                Some(Change::New(self.last_in))
            }
            Message::Ack { to, id } => {
                let message = self.answered(&source, to, id)?;
                message.state = State::Acknowledged { at_ms: now };
                Some(Change::Acknowledged(message.number))
            }
            Message::Rej { to, id } => {
                let message = self.answered(&source, to, id)?;
                message.state = State::Failed {
                    at_ms: now,
                    why: "rejected by the addressee".into(),
                };
                Some(Change::Rejected(message.number))
            }
            Message::Text { .. } => None,
        }
    }

    /// Expire messages that got no answer. Returns their numbers. A late
    /// acknowledgement still counts.
    pub fn expire(&mut self, now_ms: i64) -> Vec<u32> {
        let mut expired = Vec::new();
        for message in &mut self.outbox {
            if matches!(message.state, State::Sent { at_ms } if now_ms - at_ms > ANSWER_WINDOW_MS) {
                message.state = State::Expired { at_ms: now_ms };
                expired.push(message.number);
            }
        }
        expired
    }

    /// The sent message an answer from `source` to `to` quoting `id` is for.
    fn answered(&mut self, source: &str, to: &str, id: &str) -> Option<&mut Outgoing> {
        self.outbox.iter_mut().rev().find(|message| {
            message.number.to_string() == id
                && same(&message.to, source)
                && message.from.as_deref().is_some_and(|from| same(from, to))
                && !matches!(message.state, State::Queued | State::Acknowledged { .. })
        })
    }

    fn outgoing(&mut self, number: u32) -> Result<&mut Outgoing, MailError> {
        // Numbers wrap, so the newest one with this number is meant.
        self.outbox
            .iter_mut()
            .rev()
            .find(|message| message.number == number)
            .ok_or(MailError::Unknown(number))
    }
}

/// `text` as an address is written: upper case, without `-0`.
fn station(text: &str) -> Result<String, MailError> {
    Address::parse(&text.trim().to_ascii_uppercase())
        .map(|address| address.to_string())
        .map_err(|_| MailError::Address(text.into()))
}

fn same(a: &str, b: &str) -> bool {
    a.strip_suffix("-0")
        .unwrap_or(a)
        .eq_ignore_ascii_case(b.strip_suffix("-0").unwrap_or(b))
}

fn frame(from: &str, path: &[&str], info: &str) -> Result<Frame, MailError> {
    for hop in path {
        station(hop)?;
    }
    Frame::ui(from, DESTINATION, path, info.as_bytes())
        .map_err(|_| MailError::Address(path.join(",")))
}

#[cfg(test)]
mod tests {
    use super::super::{kiss, Receiver};
    use super::*;

    const MINUTE: i64 = 60_000;

    /// What a station hears when `frame` is on the air.
    fn hear(frame: &Frame, now: i64) -> Report {
        let wire = kiss::encode(0, kiss::DATA, &frame.encode());
        Receiver::new().push(&wire, now).remove(0).unwrap()
    }

    fn text(from: &str, info: &str, now: i64) -> Report {
        hear(
            &Frame::ui(from, DESTINATION, &[], info.as_bytes()).unwrap(),
            now,
        )
    }

    #[test]
    fn a_message_goes_there_and_its_acknowledgement_comes_back() {
        let (mut here, mut there) = (Mailbox::default(), Mailbox::default());
        let number = here.queue("n0call-7", " hello from the hill ").unwrap();
        assert_eq!(here.outbox[0].state, State::Queued);

        let sent = here.start(number, "N0CALL-1", &["WIDE1-1"], 0).unwrap();
        assert_eq!(sent.info, b":N0CALL-7 :hello from the hill{1");
        here.handed_over(number, Ok(()), 10).unwrap();
        assert_eq!(here.outbox[0].state, State::Sent { at_ms: 10 });

        assert_eq!(
            there.receive(&hear(&sent, 20), "N0CALL-7"),
            Some(Change::New(1))
        );
        assert_eq!(there.inbox[0].text, "hello from the hill");
        // Nothing is acknowledged until the operator does it.
        assert_eq!(there.inbox[0].acknowledged, 0);
        let ack = there.acknowledgement(1, &[]).unwrap();
        assert_eq!(ack.info, b":N0CALL-1 :ack1");
        there.acknowledged(1);
        assert_eq!(there.inbox[0].acknowledged, 1);

        assert_eq!(
            here.receive(&hear(&ack, 30), "N0CALL-1"),
            Some(Change::Acknowledged(1))
        );
        assert_eq!(here.outbox[0].state, State::Acknowledged { at_ms: 30 });
        // It is finished: a second acknowledgement changes nothing, and it
        // cannot be sent again.
        assert_eq!(here.receive(&hear(&ack, 40), "N0CALL-1"), None);
        assert_eq!(
            here.start(1, "N0CALL-1", &[], 50),
            Err(MailError::Finished(1))
        );
    }

    #[test]
    fn a_message_sent_again_is_kept_once() {
        let mut mailbox = Mailbox::default();
        let call = "N0CALL-7";
        let info = ":N0CALL-7 :hello{42";
        assert_eq!(
            mailbox.receive(&text("N0CALL-1", info, 0), call),
            Some(Change::New(1))
        );
        let mut copy = text("N0CALL-1", info, 5);
        copy.duplicate = true;
        assert_eq!(mailbox.receive(&copy, call), None);
        let later = text("N0CALL-1", info, 60 * MINUTE);
        assert_eq!(mailbox.receive(&later, call), Some(Change::Again(1)));

        // Another number, another sender and another text are new messages.
        for (from, info) in [
            ("N0CALL-1", ":N0CALL-7 :hello{43"),
            ("N0CALL-2", ":N0CALL-7 :hello{42"),
            ("N0CALL-1", ":N0CALL-7 :goodbye{42"),
        ] {
            assert!(matches!(
                mailbox.receive(&text(from, info, 1), call),
                Some(Change::New(_))
            ));
        }
        // Without a number, only a quick repeat is the same message.
        let plain = ":N0CALL-7 :net at seven";
        for (at, new) in [(0, true), (MINUTE, false), (120 * MINUTE, true)] {
            let change = mailbox.receive(&text("N0CALL-1", plain, at), call);
            assert_eq!(matches!(change, Some(Change::New(_))), new, "{at}");
        }
        assert!(matches!(
            mailbox.acknowledgement(5, &[]),
            Err(MailError::NoNumber(5))
        ));
    }

    #[test]
    fn answers_count_only_from_the_addressee_to_the_sender_for_that_number() {
        let mut mailbox = Mailbox::default();
        mailbox.queue("N0CALL-7", "one").unwrap();
        let ack = ":N0CALL-1 :ack1";
        // Not sent yet, so nothing can have been acknowledged.
        assert_eq!(mailbox.receive(&text("N0CALL-7", ack, 0), "N0CALL-1"), None);
        mailbox.start(1, "N0CALL-1", &[], 0).unwrap();
        mailbox.handed_over(1, Ok(()), 0).unwrap();
        for (from, info) in [
            ("N0CALL-8", ack),
            ("N0CALL-7", ":N0CALL-2 :ack1"),
            ("N0CALL-7", ":N0CALL-1 :ack11"),
        ] {
            assert_eq!(
                mailbox.receive(&text(from, info, 1), "N0CALL-1"),
                None,
                "{from} {info}"
            );
        }
        let rejected = mailbox.receive(&text("N0CALL-7", ":N0CALL-1 :rej1", 2), "N0CALL-1");
        assert_eq!(rejected, Some(Change::Rejected(1)));
        assert!(matches!(mailbox.outbox[0].state, State::Failed { .. }));
        // A message for another station is not ours.
        let other = text("N0CALL-7", ":N0CALL-2 :hello{1", 3);
        assert_eq!(mailbox.receive(&other, "N0CALL-1"), None);
        assert!(mailbox.inbox.is_empty());
    }

    #[test]
    fn only_a_sent_message_expires_and_a_late_answer_still_counts() {
        let mut mailbox = Mailbox::default();
        for text in ["waiting", "sent", "cut off", "refused"] {
            mailbox.queue("N0CALL-7", text).unwrap();
        }
        for number in 2..=4 {
            mailbox.start(number, "N0CALL-1", &[], 0).unwrap();
        }
        mailbox.handed_over(2, Ok(()), 0).unwrap();
        mailbox
            .handed_over(4, Err("the TNC went away".into()), 0)
            .unwrap();
        assert!(mailbox.expire(ANSWER_WINDOW_MS).is_empty());
        assert_eq!(mailbox.expire(ANSWER_WINDOW_MS + 1), [2]);
        assert_eq!(mailbox.outbox[0].state, State::Queued);
        // One that was cut off stays as it was. Nobody knows whether it went out.
        assert_eq!(mailbox.outbox[2].state, State::Sending { at_ms: 0 });
        assert!(matches!(mailbox.outbox[3].state, State::Failed { .. }));

        let late = text("N0CALL-7", ":N0CALL-1 :ack2", 60 * MINUTE);
        assert_eq!(
            mailbox.receive(&late, "N0CALL-1"),
            Some(Change::Acknowledged(2))
        );
    }

    #[test]
    fn what_cannot_be_sent_is_refused_and_the_rest_reads_back() {
        let mut mailbox = Mailbox::default();
        for bad in ["", "TOOLONG1", "N0CALL-16", "N0 CALL"] {
            assert!(
                matches!(mailbox.queue(bad, "hi"), Err(MailError::Address(_))),
                "{bad}"
            );
        }
        for bad in [
            "",
            "  ",
            "a{1",
            "a|b",
            "a~b",
            "caf\u{e9}",
            "two\nlines",
            &"x".repeat(68),
        ] {
            assert_eq!(
                mailbox.queue("N0CALL", bad),
                Err(MailError::Text),
                "{bad:?}"
            );
        }
        assert!(mailbox.outbox.is_empty());
        let longest = "}x".repeat(33) + "z";
        mailbox.queue("N0CALL", &longest).unwrap();
        assert!(mailbox.start(1, "N0CALL-1", &["WIDE 1"], 0).is_err());
        assert_eq!(mailbox.outbox[0].state, State::Queued);
        let sent = mailbox.start(1, "N0CALL-1", &[], 0).unwrap();
        let Some(Ok(Aprs::Message(Message::Text { text, id, .. }))) = hear(&sent, 0).aprs else {
            panic!("not a message");
        };
        assert_eq!((text, id), (longest, Some("1".into())));
        assert_eq!(
            mailbox.start(9, "N0CALL-1", &[], 0),
            Err(MailError::Unknown(9))
        );
    }

    #[test]
    fn numbers_wrap_without_reaching_an_older_message() {
        let mut mailbox = Mailbox::default();
        mailbox.queue("N0CALL-7", "old").unwrap();
        mailbox.last_out = MAX_NUMBER;
        assert_eq!(mailbox.queue("N0CALL-7", "new"), Ok(1));
        let sent = mailbox.start(1, "N0CALL-1", &[], 0).unwrap();
        assert!(sent.info.ends_with(b":new{1"));
        assert_eq!(mailbox.outbox[0].state, State::Queued);
    }
}
