// SPDX-License-Identifier: GPL-2.0-or-later

//! The native API: one JSON object per line, each way.
//!
//! It is meant for programs that exchange small messages over the air,
//! such as a game between two operators, as well as for full control of
//! the modem. Every request is an object with an `op` and, optionally,
//! an `id` of any type, which comes back in the reply and in the events
//! the request causes.
//!
//! | `op`        | fields                                     | does                                  |
//! |-------------|--------------------------------------------|---------------------------------------|
//! | `hello`     |                                            | version, callsign and limits          |
//! | `status`    |                                            | session state, queue, listen setting  |
//! | `mycall`    | `call`                                     | sets the callsign while idle          |
//! | `listen`    | `on`, optional `while_connected`           | whether to answer connect requests    |
//! | `datagram`  | `to` (`*` or a call), `text` or `base64`, optional `port` (0-255) and `bandwidth_hz` | one unacknowledged message |
//! | `send`      | `to`, `text` or `base64`                   | acknowledged data, in its own session or the one up with `to` |
//! | `connect`   | `to`, optional `text` or `base64`, and `resumable` | opens a session that stays up |
//! | `write`     | `text` or `base64`                         | adds data to the session that is up   |
//! | `disconnect`|                                            | ends the session once all is through  |
//! | `broadcast` | `name`, `text` or `base64`, optional `compress`, `sign` and `bandwidth_hz` | a file to every station |
//! | `abort`     |                                            | drops the session or broadcast        |
//! | `transfers` | `on`                                       | whether this client gets `transfer` events |
//! | `monitor`   | `on`                                       | whether this client gets `busy` and `level` events |
//! | `saved`     |                                            | unfinished broadcasts left from before a restart, and broken sessions |
//! | `resume`    | optional `transfer`, or `session`          | carries on with one broadcast, or all, or one session |
//! | `discard`   | optional `transfer`, or `session`          | forgets one broadcast, or all, or one session |
//!
//! `listen` changes the station's setting, which stays when the client
//! leaves. With `"while_connected": true` it leaves the setting alone: the
//! station answers as long as any client that asked so is connected. A
//! program that serves callers should use this, so that the radio does not go
//! on answering without it. `listen` in the reply to `status` is whether the
//! station answers now.
//!
//! A station started with `--save-broadcasts` keeps what it has heard of
//! unfinished broadcasts. After a restart it does nothing with them until
//! a client decides. The reply to `saved` has `kept`, and `transfers` with
//! the `transfer` ID, as in `transfer` events, and `packets` of each. The
//! reply to `resume` and `discard` has the number of `transfers`. A resumed
//! file is reported like any other, once it is whole and verified.
//!
//! A station started with `--save-sessions` can also resume sessions that
//! broke. `connect` with `"resumable": true` opens one, in on-air version 4,
//! which the other station must have turned on too; the reply has its
//! `session` ID. The reply to `saved` then has `sessions`: the `session` ID,
//! the `peer`, the bytes `sent` and confirmed, `received`, and `waiting` to
//! be sent. `resume` with `session` calls the peer and goes on; `discard`
//! with `session` forgets it. An incoming call that resumes one is answered
//! like any other call. Either way a `resumed` event follows `connected`,
//! with the bytes of each stream already through: `received` events go on
//! from there. `delivered` comes for the `resume` request when all that was
//! waiting is confirmed. `abort` keeps a session that can be resumed. If the
//! two stations do not agree on what was sent, `failed` gives the reason
//! `cannot_resume`, and the session stays saved until it is discarded.
//!
//! `bandwidth_hz` is 500, 2300 or 2800 and picks the profile of one
//! datagram or broadcast; without it the station's own is used, which
//! `hello` gives as `broadcast_bandwidth_hz`. Sessions always use 2300.
//! Every station listens for all of them.
//!
//! A station started with a signing key signs every broadcast, unless the
//! request has `"sign": false`; `hello` then gives its `public_key`.
//! `"sign": true` is refused without a key. A signature proves who sent
//! the file and hides nothing.
//!
//! With `--known-keys`, a `file` event whose signature is valid also has
//! `known_key`, and `signer` with the operator's name for a listed key.
//! `from` is only what the sender wrote; `signer` is who signed.
//!
//! A reply is `{"reply": op, "id": ...}` with any results, or
//! `{"reply": "error", "id": ..., "error": text}`. Events are
//! `{"event": name, ...}`: `state`, `connected`, `resumed`, `disconnected`,
//! `failed`, `aborted`, `received`, `delivered`, `acknowledged`,
//! `turn`, `datagram`, `file`, `sent`, `mode` and `identified`.
//! A client that asks with `transfers` also gets `transfer` events:
//! progress reports without any data, described in [`crate::transfer`].
//! Clients that do not ask see exactly what they saw before.
//!
//! A client that asks with `monitor` gets `{"event": "busy", "busy": ...}`
//! when the station starts or stops hearing another signal, which also
//! holds back its own transmissions; the reply gives the state now. A
//! station on a radio also sends a `level` event each second with
//! `peak_db` and `average_db` of the audio received, relative to full
//! scale, and `clipped`. The station's own transmissions are left out, so
//! there may be none while it sends. Simulated stations have no level.
//!
//! In a session, data goes both ways: `received` events carry the
//! other station's data in order, as it arrives, whichever station
//! called. `delivered` comes once per `send`, `connect` or `write` when
//! all its data is confirmed; `acknowledged` gives the running total
//! confirmed; `turn` says whether this station now sends. Payloads always come as `base64`,
//! and also as `text` when they are valid UTF-8.

use fathommodem_broadcast::SignatureStatus;
use fathommodem_link::{Callsign, FailReason};
use fathommodem_phy::ProfileId;
use fathommodem_rt::radio::AudioLevel;

use crate::base64;
use crate::engine::{Addressee, FileOptions, HostEvent, LinkState};
use crate::json::{object, Value};
use crate::known_keys::{KnownKeys, Signer};
use crate::transfer::Transfer;

/// What a `resume` or `discard` request is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    /// One unfinished broadcast by transfer ID, or all.
    Broadcast(Option<String>),
    /// One broken session by ID.
    Session(String),
}

/// A request from a native client.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Version, callsign and limits.
    Hello,
    /// Session state and settings.
    Status,
    /// Set the callsign.
    MyCall(Callsign),
    /// Answer connect requests or not.
    Listen {
        /// Whether to answer.
        on: bool,
        /// Only for as long as this client is connected.
        while_connected: bool,
    },
    /// Send an unacknowledged message.
    Datagram {
        /// Who it is for.
        to: Addressee,
        /// Which program or message type it is for.
        port: u8,
        /// The message.
        data: Vec<u8>,
        /// Profile, if not the station's own.
        profile: Option<ProfileId>,
    },
    /// Send data in a session.
    Send {
        /// The station.
        to: Callsign,
        /// The data.
        data: Vec<u8>,
    },
    /// Broadcast a file.
    Broadcast {
        /// File name.
        name: String,
        /// Contents.
        data: Vec<u8>,
        /// Compression, signature and profile.
        options: FileOptions,
    },
    /// Open a session that stays up.
    Connect {
        /// The station.
        to: Callsign,
        /// Data to send first.
        data: Vec<u8>,
        /// Whether it can be resumed if it breaks.
        resumable: bool,
    },
    /// Add data to the session that is up.
    Write(Vec<u8>),
    /// End the session once everything has gone through.
    Disconnect,
    /// Drop the session or broadcast under way.
    Abort,
    /// Whether this client gets `transfer` events.
    Transfers(bool),
    /// Whether this client gets `busy` and `level` events.
    Monitor(bool),
    /// List the unfinished broadcasts left from before a restart.
    Saved,
    /// Carry on with it.
    Resume(Kept),
    /// Forget it.
    Discard(Kept),
}

impl Request {
    /// The `op` that names this request.
    #[must_use]
    pub fn op(&self) -> &'static str {
        match self {
            Self::Hello => "hello",
            Self::Status => "status",
            Self::MyCall(_) => "mycall",
            Self::Listen { .. } => "listen",
            Self::Datagram { .. } => "datagram",
            Self::Send { .. } => "send",
            Self::Broadcast { .. } => "broadcast",
            Self::Abort => "abort",
            Self::Connect { .. } => "connect",
            Self::Write(_) => "write",
            Self::Disconnect => "disconnect",
            Self::Transfers(_) => "transfers",
            Self::Monitor(_) => "monitor",
            Self::Saved => "saved",
            Self::Resume(_) => "resume",
            Self::Discard(_) => "discard",
        }
    }
}

/// A request line that could not be read: the error text, and the
/// request's `id` if one was found.
#[derive(Clone, Debug, PartialEq)]
pub struct RequestError {
    /// The request's `id`, if any.
    pub id: Option<Value>,
    /// What was wrong.
    pub message: String,
}

fn payload(v: &Value) -> Result<Vec<u8>, String> {
    match (v.get("text"), v.get("base64")) {
        (Some(Value::String(t)), None) => Ok(t.clone().into_bytes()),
        (None, Some(Value::String(b))) => {
            base64::decode(b).ok_or_else(|| "base64 is not valid".to_string())
        }
        _ => Err("expected text or base64".to_string()),
    }
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("expected {key}"))
}

/// The bandwidth that names `profile` to clients, in hertz.
#[must_use]
pub fn bandwidth_hz(profile: ProfileId) -> u64 {
    match profile {
        ProfileId::Narrow500 => 500,
        ProfileId::Wide2300 | ProfileId::Robust2300 => 2300,
        ProfileId::Wide2800 => 2800,
    }
}

fn bandwidth(v: &Value) -> Result<Option<ProfileId>, String> {
    let Some(value) = v.get("bandwidth_hz") else {
        return Ok(None);
    };
    [
        ProfileId::Narrow500,
        ProfileId::Wide2300,
        ProfileId::Wide2800,
    ]
    .into_iter()
    .find(|&p| value.as_f64() == Some(bandwidth_hz(p) as f64))
    .map(Some)
    .ok_or_else(|| "bandwidth_hz must be 500, 2300 or 2800".to_string())
}

/// One session, one transfer, or all transfers when neither is named. A
/// name that is not text is refused, so it can never mean all.
fn kept(v: &Value) -> Result<Kept, String> {
    match (v.get("session"), v.get("transfer")) {
        (None, None) => Ok(Kept::Broadcast(None)),
        (None, Some(Value::String(id))) => Ok(Kept::Broadcast(Some(id.clone()))),
        (None, Some(_)) => Err("transfer must be a transfer ID".to_string()),
        (Some(Value::String(id)), None) => Ok(Kept::Session(id.clone())),
        (Some(_), None) => Err("session must be a session ID".to_string()),
        (Some(_), Some(_)) => Err("expected transfer or session, not both".to_string()),
    }
}

fn callsign(text: &str) -> Result<Callsign, String> {
    Callsign::new(text).map_err(|_| "bad callsign".to_string())
}

/// Read one request line. Returns the request and its `id`.
///
/// # Errors
///
/// If the line is not a valid request.
pub fn parse_request(line: &str) -> Result<(Request, Option<Value>), RequestError> {
    let value = crate::json::parse(line).map_err(|e| RequestError {
        id: None,
        message: e.to_string(),
    })?;
    let id = value.get("id").cloned();
    let fail = |message: String| RequestError {
        id: id.clone(),
        message,
    };
    if !matches!(value, Value::Object(_)) {
        return Err(fail("expected an object".to_string()));
    }
    let op = field(&value, "op").map_err(fail)?;
    let request = match op {
        "hello" => Request::Hello,
        "status" => Request::Status,
        "abort" => Request::Abort,
        "mycall" => Request::MyCall(field(&value, "call").and_then(callsign).map_err(fail)?),
        "listen" => Request::Listen {
            on: value
                .get("on")
                .and_then(Value::as_bool)
                .ok_or_else(|| fail("expected on".to_string()))?,
            while_connected: match value.get("while_connected") {
                None => false,
                Some(v) => v
                    .as_bool()
                    .ok_or_else(|| fail("bad while_connected".to_string()))?,
            },
        },
        "datagram" => Request::Datagram {
            to: field(&value, "to")
                .and_then(|t| Addressee::parse(t).ok_or_else(|| "bad address".to_string()))
                .map_err(fail)?,
            port: match value.get("port") {
                None => 0,
                Some(v) => v
                    .as_f64()
                    .filter(|p| p.fract() == 0.0 && (0.0..=255.0).contains(p))
                    .map(|p| p as u8)
                    .ok_or_else(|| fail("bad port".to_string()))?,
            },
            data: payload(&value).map_err(fail)?,
            profile: bandwidth(&value).map_err(fail)?,
        },
        "send" => Request::Send {
            to: field(&value, "to").and_then(callsign).map_err(fail)?,
            data: payload(&value).map_err(fail)?,
        },
        "connect" => Request::Connect {
            to: field(&value, "to").and_then(callsign).map_err(fail)?,
            data: if value.get("text").is_none() && value.get("base64").is_none() {
                Vec::new()
            } else {
                payload(&value).map_err(fail)?
            },
            resumable: match value.get("resumable") {
                None => false,
                Some(v) => v
                    .as_bool()
                    .ok_or_else(|| fail("resumable must be true or false".to_string()))?,
            },
        },
        "write" => Request::Write(payload(&value).map_err(fail)?),
        "disconnect" => Request::Disconnect,
        "transfers" => Request::Transfers(
            value
                .get("on")
                .and_then(Value::as_bool)
                .ok_or_else(|| fail("expected on".to_string()))?,
        ),
        "monitor" => Request::Monitor(
            value
                .get("on")
                .and_then(Value::as_bool)
                .ok_or_else(|| fail("expected on".to_string()))?,
        ),
        "saved" => Request::Saved,
        "resume" => Request::Resume(kept(&value).map_err(fail)?),
        "discard" => Request::Discard(kept(&value).map_err(fail)?),
        "broadcast" => Request::Broadcast {
            name: field(&value, "name").map_err(fail)?.to_string(),
            data: payload(&value).map_err(fail)?,
            options: FileOptions {
                compress: value
                    .get("compress")
                    .and_then(Value::as_bool)
                    .unwrap_or(true),
                sign: match value.get("sign") {
                    None => None,
                    Some(v) => Some(
                        v.as_bool()
                            .ok_or_else(|| fail("sign must be true or false".to_string()))?,
                    ),
                },
                profile: bandwidth(&value).map_err(fail)?,
            },
        },
        _ => return Err(fail("unknown op".to_string())),
    };
    Ok((request, id))
}

fn with_id(mut v: Value, id: Option<&Value>) -> Value {
    if let (Value::Object(fields), Some(id)) = (&mut v, id) {
        fields.insert(1, ("id".to_string(), id.clone()));
    }
    v
}

/// A successful reply to `op`, with `fields` after the `reply` and `id`.
#[must_use]
pub fn reply(op: &str, id: Option<&Value>, fields: Vec<(String, Value)>) -> String {
    let mut all = vec![("reply".to_string(), Value::from(op))];
    all.extend(fields);
    with_id(Value::Object(all), id).to_json()
}

/// An error reply.
#[must_use]
pub fn error(id: Option<&Value>, message: &str) -> String {
    with_id(
        object([("reply", "error".into()), ("error", message.into())]),
        id,
    )
    .to_json()
}

fn bytes_fields(data: &[u8], out: &mut Vec<(String, Value)>) {
    if let Ok(text) = std::str::from_utf8(data) {
        out.push(("text".to_string(), text.into()));
    }
    out.push(("base64".to_string(), base64::encode(data).into()));
}

/// Bytes as lower-case hexadecimal.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn signature(status: &SignatureStatus) -> Value {
    match status {
        SignatureStatus::Unsigned => "unsigned".into(),
        SignatureStatus::Valid(key) => format!("valid {}", hex(key)).into(),
        SignatureStatus::Invalid(key) => format!("invalid {}", hex(key)).into(),
    }
}

/// The lower-case name of a session state.
#[must_use]
pub fn state_name(state: LinkState) -> &'static str {
    match state {
        LinkState::Idle => "idle",
        LinkState::Connecting => "connecting",
        LinkState::Connected => "connected",
        LinkState::Disconnecting => "disconnecting",
    }
}

fn reason(reason: FailReason) -> &'static str {
    match reason {
        FailReason::NoAnswer => "no_answer",
        FailReason::LinkLost => "link_lost",
        FailReason::Idle => "idle",
        FailReason::CannotResume => "cannot_resume",
        FailReason::BadData => "bad_data",
    }
}

/// The `transfer` event line for `transfer`.
#[must_use]
pub fn transfer_event(transfer: &Transfer) -> String {
    let mut all = vec![("event".to_string(), Value::from("transfer"))];
    all.extend(transfer.fields());
    Value::Object(all).to_json()
}

/// The `busy` event line.
#[must_use]
pub fn busy_event(busy: bool) -> String {
    object([("event", "busy".into()), ("busy", busy.into())]).to_json()
}

/// The `level` event line, in tenths of a dB.
#[must_use]
pub fn level_event(level: &AudioLevel) -> String {
    let tenths = |db: f32| Value::from((f64::from(db) * 10.0).round() / 10.0);
    object([
        ("event", "level".into()),
        ("peak_db", tenths(level.peak_db)),
        ("average_db", tenths(level.average_db)),
        ("clipped", level.clipped.into()),
    ])
    .to_json()
}

/// The event line for `event`, with `id` for the request that caused it.
/// With `known` keys, a file with a valid signature says whether its key is
/// listed and by what name.
#[must_use]
pub fn event(event: &HostEvent, id: Option<&Value>, known: Option<&KnownKeys>) -> String {
    let mut f: Vec<(String, Value)> = Vec::new();
    let name = match event {
        HostEvent::State(state) => {
            f.push(("state".into(), state_name(*state).into()));
            "state"
        }
        HostEvent::Connected { remote, caller } => {
            f.push(("remote".into(), remote.as_str().into()));
            f.push(("caller".into(), (*caller).into()));
            "connected"
        }
        HostEvent::Resumed {
            remote,
            session,
            sent,
            received,
        } => {
            f.push(("remote".into(), remote.as_str().into()));
            f.push(("session".into(), session.as_str().into()));
            f.push(("sent".into(), (*sent).into()));
            f.push(("received".into(), (*received).into()));
            "resumed"
        }
        HostEvent::Disconnected { remote } => {
            f.push(("remote".into(), remote.as_str().into()));
            "disconnected"
        }
        HostEvent::Failed {
            remote, reason: r, ..
        } => {
            f.push(("remote".into(), remote.as_str().into()));
            f.push(("reason".into(), reason(*r).into()));
            "failed"
        }
        HostEvent::Aborted { .. } => "aborted",
        HostEvent::Received { from, data } => {
            f.push(("from".into(), from.as_str().into()));
            bytes_fields(data, &mut f);
            "received"
        }
        HostEvent::Delivered { to, bytes, .. } => {
            f.push(("to".into(), to.as_str().into()));
            f.push(("bytes".into(), (*bytes).into()));
            "delivered"
        }
        HostEvent::Acknowledged {
            to,
            total,
            unconfirmed,
        } => {
            f.push(("to".into(), to.as_str().into()));
            f.push(("total".into(), (*total).into()));
            f.push(("unconfirmed".into(), (*unconfirmed).into()));
            "acknowledged"
        }
        HostEvent::Turn { sending } => {
            f.push(("sending".into(), (*sending).into()));
            "turn"
        }
        HostEvent::Datagram {
            from,
            to,
            port,
            data,
        } => {
            f.push(("from".into(), from.as_str().into()));
            f.push(("to".into(), to.as_str().into()));
            f.push(("port".into(), u64::from(*port).into()));
            bytes_fields(data, &mut f);
            "datagram"
        }
        HostEvent::File(file) => {
            f.push(("from".into(), file.station.as_str().into()));
            f.push(("name".into(), file.name.as_str().into()));
            f.push(("type".into(), file.type_hint.as_str().into()));
            f.push(("compressed".into(), file.compressed.into()));
            f.push(("signature".into(), signature(&file.signature)));
            match known.map_or(Signer::None, |k| k.signer(&file.signature)) {
                Signer::Known(name) => {
                    f.push(("known_key".into(), true.into()));
                    f.push(("signer".into(), name.into()));
                }
                Signer::Unknown => f.push(("known_key".into(), false.into())),
                Signer::None => {}
            }
            bytes_fields(&file.contents, &mut f);
            "file"
        }
        HostEvent::Sent { .. } => "sent",
        HostEvent::Mode(mode) => {
            f.push(("mode".into(), u64::from(*mode).into()));
            "mode"
        }
        HostEvent::Identified(call) => {
            f.push(("call".into(), call.as_str().into()));
            "identified"
        }
    };
    let mut all = vec![("event".to_string(), Value::from(name))];
    all.extend(f);
    with_id(Value::Object(all), id).to_json()
}

#[cfg(test)]
mod tests {
    use super::{error, event, parse_request, reply, Request};
    use crate::engine::{Addressee, HostEvent};
    use crate::json::Value;
    use fathommodem_link::Callsign;

    #[test]
    fn reads_requests() {
        let (r, id) =
            parse_request(r#"{"op":"datagram","id":7,"to":"K1AMXT","text":"e2e4"}"#).unwrap();
        assert_eq!(id, Some(Value::Number(7.0)));
        assert_eq!(
            r,
            Request::Datagram {
                to: Addressee::Station(Callsign::new("K1AMXT").unwrap()),
                port: 0,
                data: b"e2e4".to_vec(),
                profile: None,
            }
        );
        let (r, id) = parse_request(r#"{"op":"send","to":"k1abc","base64":"AAEC"}"#).unwrap();
        assert_eq!(id, None);
        assert_eq!(
            r,
            Request::Send {
                to: Callsign::new("K1ABC").unwrap(),
                data: vec![0, 1, 2]
            }
        );
        let (r, _) = parse_request(r#"{"op":"datagram","to":"*","port":9,"text":""}"#).unwrap();
        assert_eq!(
            r,
            Request::Datagram {
                to: Addressee::All,
                port: 9,
                data: vec![],
                profile: None,
            }
        );
        assert_eq!(
            parse_request(r#"{"op":"listen","on":false}"#).unwrap().0,
            Request::Listen {
                on: false,
                while_connected: false
            }
        );
        assert_eq!(
            parse_request(r#"{"op":"listen","on":true,"while_connected":true}"#)
                .unwrap()
                .0,
            Request::Listen {
                on: true,
                while_connected: true
            }
        );
        assert_eq!(
            parse_request(r#"{"op":"transfers","on":true}"#).unwrap().0,
            Request::Transfers(true)
        );
        assert!(parse_request(r#"{"op":"transfers"}"#).is_err());
        assert_eq!(
            parse_request(r#"{"op":"monitor","on":true}"#).unwrap().0,
            Request::Monitor(true)
        );
        assert!(parse_request(r#"{"op":"monitor","on":1}"#).is_err());
        assert_eq!(
            parse_request(r#"{"op":"connect","to":"K1AMXT"}"#)
                .unwrap()
                .0,
            Request::Connect {
                to: Callsign::new("K1AMXT").unwrap(),
                data: vec![],
                resumable: false,
            }
        );
        assert_eq!(
            parse_request(r#"{"op":"write","text":"QTC 1"}"#).unwrap().0,
            Request::Write(b"QTC 1".to_vec())
        );
        assert_eq!(
            parse_request(r#"{"op":"disconnect"}"#).unwrap().0,
            Request::Disconnect
        );
    }

    #[test]
    fn a_broadcast_may_ask_for_a_signature_or_none() {
        let sign = |extra: &str| {
            let line = format!(r#"{{"op":"broadcast","name":"a","text":"x"{extra}}}"#);
            parse_request(&line).map(|(r, _)| match r {
                Request::Broadcast { options, .. } => options.sign,
                other => panic!("{other:?}"),
            })
        };
        assert_eq!(sign(""), Ok(None));
        assert_eq!(sign(r#","sign":true"#), Ok(Some(true)));
        assert_eq!(sign(r#","sign":false"#), Ok(Some(false)));
        // A mistake must not send an unsigned file.
        assert!(sign(r#","sign":"yes""#).is_err());
    }

    #[test]
    fn a_request_may_name_its_bandwidth() {
        use fathommodem_phy::ProfileId;
        let of = |line: &str| {
            parse_request(line).map(|(r, _)| match r {
                Request::Broadcast { options, .. } => options.profile,
                Request::Datagram { profile, .. } => profile,
                other => panic!("{other:?}"),
            })
        };
        for (extra, want) in [
            ("", None),
            (r#","bandwidth_hz":500"#, Some(ProfileId::Narrow500)),
            (r#","bandwidth_hz":2300"#, Some(ProfileId::Wide2300)),
            (r#","bandwidth_hz":2800"#, Some(ProfileId::Wide2800)),
        ] {
            let file = format!(r#"{{"op":"broadcast","name":"a","text":"x"{extra}}}"#);
            assert_eq!(of(&file), Ok(want));
            let datagram = format!(r#"{{"op":"datagram","to":"*","text":"x"{extra}}}"#);
            assert_eq!(of(&datagram), Ok(want));
        }
        for bad in ["501", "\"500\"", "null"] {
            let line = format!(r#"{{"op":"datagram","to":"*","text":"x","bandwidth_hz":{bad}}}"#);
            assert!(of(&line).is_err(), "{bad}");
        }
    }

    #[test]
    fn bad_requests_keep_their_id() {
        let e = parse_request(r#"{"op":"fly","id":"a"}"#).unwrap_err();
        assert_eq!(e.id, Some(Value::from("a")));
        for line in [
            "nope",
            "[]",
            r#"{"op":"send","to":"K1AMXT"}"#,
            r#"{"op":"send","to":"??","text":"x"}"#,
            r#"{"op":"datagram","to":"K1AMXT","text":"x","base64":"eA=="}"#,
            r#"{"op":"datagram","to":"K1AMXT","base64":"!"}"#,
            r#"{"op":"datagram","to":"K1AMXT","port":256,"text":"x"}"#,
            r#"{"op":"datagram","to":"K1AMXT","port":1.5,"text":"x"}"#,
            r#"{"op":"listen"}"#,
            r#"{"op":"listen","on":true,"while_connected":1}"#,
            r#"{"op":"write"}"#,
            r#"{"op":"connect","text":"x"}"#,
            r#"{"op":"connect","to":"K1AMXT","resumable":1}"#,
            r#"{"op":"discard","session":"a","transfer":"b"}"#,
        ] {
            assert!(parse_request(line).is_err(), "{line}");
        }
    }

    #[test]
    fn writes_replies_and_events() {
        let id = Value::from("m1");
        assert_eq!(
            reply("datagram", Some(&id), vec![]),
            r#"{"reply":"datagram","id":"m1"}"#
        );
        assert_eq!(super::busy_event(true), r#"{"event":"busy","busy":true}"#);
        assert_eq!(
            super::level_event(&fathommodem_rt::radio::AudioLevel {
                peak_db: -6.04,
                average_db: -20.0,
                clipped: false
            }),
            r#"{"event":"level","peak_db":-6,"average_db":-20,"clipped":false}"#
        );
        assert_eq!(error(None, "busy"), r#"{"reply":"error","error":"busy"}"#);
        let e = HostEvent::Datagram {
            from: Callsign::new("N0CALL").unwrap(),
            to: Addressee::All,
            port: 4,
            data: b"hi".to_vec(),
        };
        assert_eq!(
            event(&e, None, None),
            r#"{"event":"datagram","from":"N0CALL","to":"*","port":4,"text":"hi","base64":"aGk="}"#
        );
        assert_eq!(
            event(&HostEvent::Sent { tag: Some(1) }, Some(&id), None),
            r#"{"event":"sent","id":"m1"}"#
        );
    }
}
