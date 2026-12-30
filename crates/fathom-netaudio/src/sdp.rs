// SPDX-License-Identifier: GPL-2.0-or-later

//! Session descriptions, RFC 8866, for one run of audio.

use std::net::{IpAddr, Ipv4Addr};

use crate::{Coding, Format, LAW_RATE};

/// What a sender says about its audio.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub name: String,
    /// Tells this session from the sender's others.
    pub id: u64,
    /// Rises with each change of the description.
    pub version: u64,
    /// The sender's address.
    pub origin: IpAddr,
    /// Where the audio goes: a multicast group, or one receiver.
    pub to: IpAddr,
    pub port: u16,
    pub payload_type: u8,
    pub format: Format,
    /// Milliseconds of audio in a packet, when it is said.
    pub packet_ms: Option<u32>,
}

/// The address type of section 5.2.
fn kind(ip: IpAddr) -> &'static str {
    if ip.is_ipv4() {
        "IP4"
    } else {
        "IP6"
    }
}

/// `address` when it is of the kind that is named before it.
fn of_kind(kind: &str, address: &str) -> Option<IpAddr> {
    let ip: IpAddr = address.parse().ok()?;
    (kind == self::kind(ip)).then_some(ip)
}

/// Longest name kept.
const NAME: usize = 80;

/// `text` in one line that is safe to show.
#[must_use]
pub fn plain(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !matches!(c, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{2069}'))
        .take(NAME)
        .collect::<String>()
        .trim()
        .to_string()
}

impl Session {
    /// The description, as in a file or an announcement.
    #[must_use]
    pub fn write(&self) -> String {
        let name = plain(&self.name);
        let name = if name.is_empty() { "-" } else { &name };
        // Only IPv4 has a time to live here.
        let ttl = if self.to.is_multicast() && self.to.is_ipv4() {
            "/1"
        } else {
            ""
        };
        let mut out = format!(
            "v=0\r\n{}\r\ns={name}\r\nc=IN {} {}{ttl}\r\nt=0 0\r\nm=audio {} RTP/AVP {}\r\n",
            self.origin_line(),
            kind(self.to),
            self.to,
            self.port,
            self.payload_type
        );
        out += &format!(
            "a=rtpmap:{} {}/{}/{}\r\n",
            self.payload_type,
            self.format.coding.name(),
            self.format.rate,
            self.format.channels
        );
        if let Some(ms) = self.packet_ms {
            out += &format!("a=ptime:{ms}\r\n");
        }
        out + "a=recvonly\r\n"
    }

    /// The `o=` line without its end.
    #[must_use]
    pub fn origin_line(&self) -> String {
        format!(
            "o=- {} {} IN {} {}",
            self.id,
            self.version,
            kind(self.origin),
            self.origin
        )
    }

    /// Read a description and take the first audio in it that can be used.
    /// The error says why there is none.
    pub fn read(text: &str) -> Result<Self, String> {
        let mut lines = text
            .lines()
            .map(|line| line.trim_end_matches('\r'))
            .filter(|line| !line.is_empty());
        if lines.next() != Some("v=0") {
            return Err("this is no session description".into());
        }
        let mut name = String::new();
        let mut origin = None;
        let mut to_all = None;
        let mut media: Vec<Media> = Vec::new();
        for line in lines {
            let (kind, value) = line
                .split_once('=')
                .filter(|(kind, _)| kind.len() == 1)
                .ok_or_else(|| format!("`{}` is no line of a description", plain(line)))?;
            match (kind, media.last_mut()) {
                ("o", None) => origin = Some(read_origin(value)?),
                ("s", None) => name = plain(value),
                ("c", None) => to_all = Some(value),
                ("c", Some(media)) => media.to = Some(value),
                ("m", _) => media.push(Media::new(value)),
                ("a", Some(media)) => media.attributes.push(value),
                _ => {}
            }
        }
        let (id, version, origin) = origin.ok_or("the description has no `o=` line")?;
        let mut why = "it has no audio".to_string();
        for media in &media {
            match media.usable(to_all) {
                Ok((to, port, payload_type, format)) => {
                    let packet_ms = media
                        .attribute("ptime")
                        .and_then(|ms| ms.trim().parse().ok());
                    return Ok(Self {
                        name,
                        id,
                        version,
                        origin,
                        to,
                        port,
                        payload_type,
                        format,
                        packet_ms,
                    });
                }
                Err(reason) => why = reason,
            }
        }
        Err(why)
    }
}

/// The last of `<username> <sess-id> <sess-version> IN IP4 <address>`.
fn read_origin(value: &str) -> Result<(u64, u64, IpAddr), String> {
    let bad = || "its `o=` line cannot be read".to_string();
    let [_, id, version, "IN", kind, address] = value.split(' ').collect::<Vec<_>>()[..] else {
        return Err(bad());
    };
    if !matches!(kind, "IP4" | "IP6") {
        return Err(format!(
            "its sender has an address of kind {}, and only IP4 and IP6 are read",
            plain(kind)
        ));
    }
    // A name of a computer is allowed here. It is shown by the address the
    // description came from, so it is not looked up.
    let address = of_kind(kind, address).unwrap_or(Ipv4Addr::UNSPECIFIED.into());
    Ok((
        id.parse().map_err(|_| bad())?,
        version.parse().map_err(|_| bad())?,
        address,
    ))
}

struct Media<'a> {
    line: &'a str,
    to: Option<&'a str>,
    attributes: Vec<&'a str>,
}

impl<'a> Media<'a> {
    fn new(line: &'a str) -> Self {
        Self {
            line,
            to: None,
            attributes: Vec::new(),
        }
    }

    fn attribute(&self, name: &str) -> Option<&'a str> {
        self.attributes
            .iter()
            .find_map(|a| a.strip_prefix(name)?.strip_prefix(':'))
    }

    fn usable(&self, to_all: Option<&str>) -> Result<(IpAddr, u16, u8, Format), String> {
        let mut words = self.line.split(' ');
        if words.next() != Some("audio") {
            return Err("it has no audio".into());
        }
        let port = words.next().unwrap_or_default();
        let port = port
            .parse()
            .ok()
            .filter(|port| *port != 0)
            .ok_or("its audio has no single port")?;
        if words.next() != Some("RTP/AVP") {
            return Err("its audio is not sent as RTP/AVP, such as when it is encrypted".into());
        }
        let to = self
            .to
            .or(to_all)
            .ok_or("it does not say where the audio goes")?;
        let to = to
            .strip_prefix("IN ")
            .and_then(|to| to.split_once(' '))
            .and_then(|(kind, to)| of_kind(kind, to.split('/').next()?))
            .ok_or("its audio does not go to an IP4 or IP6 address")?;
        let mut other = String::new();
        for word in words {
            let Some(kind) = word.parse::<u8>().ok().filter(|kind| *kind < 128) else {
                continue;
            };
            match self.format(kind) {
                Ok(format) => return Ok((to, port, kind, format)),
                Err(name) => other = name,
            }
        }
        Err(format!(
            "its audio is {other}, and only L8, L16, L24, PCMU and PCMA are read"
        ))
    }

    /// The format of a payload type, or the name of one that is not read.
    fn format(&self, kind: u8) -> Result<Format, String> {
        let map = self.attributes.iter().find_map(|a| {
            let (number, map) = a.strip_prefix("rtpmap:")?.split_once(' ')?;
            (number.parse() == Ok(kind)).then_some(map.trim())
        });
        let Some(map) = map else {
            // Those that RFC 3551 table 4 gives a fixed number.
            return match kind {
                0 => Format::new(Coding::Pcmu, LAW_RATE, 1),
                8 => Format::new(Coding::Pcma, LAW_RATE, 1),
                10 => Format::new(Coding::L16, 44_100, 2),
                11 => Format::new(Coding::L16, 44_100, 1),
                _ => Err(format!("payload type {kind}")),
            };
        };
        let mut parts = map.split('/');
        let Some(coding) = parts.next().and_then(|name| name.parse().ok()) else {
            return Err(plain(map));
        };
        let rate = parts.next().and_then(|rate| rate.parse().ok());
        let channels = parts.next().map_or(Some(1), |n| n.parse().ok());
        match (rate, channels) {
            (Some(rate), Some(channels)) => Format::new(coding, rate, channels),
            _ => Err(plain(map)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        Session {
            name: "Receiver one".into(),
            id: 4_000_000_000,
            version: 2,
            origin: [192, 168, 1, 30].into(),
            to: [239, 255, 1, 2].into(),
            port: 5_004,
            payload_type: 96,
            format: Format::new(Coding::L16, 48_000, 1).unwrap(),
            packet_ms: Some(10),
        }
    }

    #[test]
    fn a_description_is_as_the_standard_has_it_and_reads_back() {
        let text = session().write();
        assert_eq!(
            text,
            "v=0\r\no=- 4000000000 2 IN IP4 192.168.1.30\r\ns=Receiver one\r\nc=IN IP4 239.255.1.2/1\r\nt=0 0\r\n\
             m=audio 5004 RTP/AVP 96\r\na=rtpmap:96 L16/48000/1\r\na=ptime:10\r\na=recvonly\r\n"
        );
        assert_eq!(Session::read(&text), Ok(session()));
        let one = Session {
            to: [192, 168, 1, 40].into(),
            packet_ms: None,
            ..session()
        };
        assert!(one.write().contains("c=IN IP4 192.168.1.40\r\n"));
        assert_eq!(Session::read(&one.write()), Ok(one));
    }

    #[test]
    fn an_ipv6_description_has_no_time_to_live() {
        let six = Session {
            origin: "fd00::30".parse().unwrap(),
            to: "ff15::101".parse().unwrap(),
            ..session()
        };
        let text = six.write();
        assert!(
            text.contains("o=- 4000000000 2 IN IP6 fd00::30\r\n"),
            "{text}"
        );
        assert!(text.contains("c=IN IP6 ff15::101\r\n"), "{text}");
        assert_eq!(Session::read(&text), Ok(six.clone()));
        // Three groups in a row; the first is taken.
        let many = text.replace("ff15::101", "ff15::101/3");
        assert_eq!(Session::read(&many), Ok(six));
    }

    #[test]
    fn the_first_usable_audio_is_taken_with_its_own_address() {
        let text = "v=0\no=jdoe 1 1 IN IP4 host.example.com\ns= \nc=IN IP4 239.1.1.1/127\nt=0 0\na=recvonly\n\
                    m=video 5000 RTP/AVP 31\n\
                    m=audio 5002 RTP/AVP 3\n\
                    m=audio 5004 RTP/AVP 3 98 11\nc=IN IP4 239.1.1.2/127\na=rtpmap:98 l16/16000/2\n";
        let read = Session::read(text).unwrap();
        assert_eq!(
            (read.to, read.port, read.payload_type),
            ([239, 1, 1, 2].into(), 5_004, 98)
        );
        assert_eq!(read.format, Format::new(Coding::L16, 16_000, 2).unwrap());
        assert_eq!(
            (read.origin, read.name.as_str()),
            (Ipv4Addr::UNSPECIFIED.into(), "")
        );
        let fixed = text.replace(" 3 98 11", " 11");
        assert_eq!(
            Session::read(&fixed).unwrap().format,
            Format::new(Coding::L16, 44_100, 1).unwrap()
        );
        for (kind, coding) in [(0, Coding::Pcmu), (8, Coding::Pcma)] {
            let fixed = text.replace(" 3 98 11", &format!(" {kind}"));
            let read = Session::read(&fixed).unwrap();
            assert_eq!(read.payload_type, kind);
            assert_eq!(read.format, Format::new(coding, 8_000, 1).unwrap());
        }
    }

    #[test]
    fn every_coding_is_named() {
        for coding in Coding::ALL {
            let one = Session {
                format: Format::new(coding, 48_000, 2).unwrap(),
                ..session()
            };
            let line = format!("a=rtpmap:96 {}/48000/2\r\n", coding.name());
            assert!(one.write().contains(&line));
            assert_eq!(Session::read(&one.write()), Ok(one));
        }
        // The example of RFC 3190, which leaves out the one channel.
        let text = session().write().replace("L16/48000/1", "L24/48000");
        assert_eq!(
            Session::read(&text).unwrap().format,
            Format::new(Coding::L24, 48_000, 1).unwrap()
        );
    }

    #[test]
    fn what_cannot_be_used_says_why() {
        let good = session().write();
        let why = |from: &str, to: &str| Session::read(&good.replace(from, to)).unwrap_err();
        assert_eq!(why("v=0", "v=1"), "this is no session description");
        assert_eq!(
            why("L16/48000/1", "L20/48000/2"),
            "its audio is L20/48000/2, and only L8, L16, L24, PCMU and PCMA are read"
        );
        assert_eq!(
            why("a=rtpmap:96 L16/48000/1\r\n", ""),
            "its audio is payload type 96, and only L8, L16, L24, PCMU and PCMA are read"
        );
        assert!(why("RTP/AVP", "RTP/SAVP").contains("encrypted"));
        assert!(why("IP4 239.255.1.2/1", "IP4 ff15::1").contains("IP4 or IP6"));
        assert!(why("IN IP4 192.168.1.30", "IN X25 1").contains("only IP4"));
        assert!(why("audio 5004", "audio 0").contains("port"));
        assert!(why("audio 5004", "text 5004").contains("no audio"));
        assert!(why("o=- 4000000000 2", "o=-").contains("`o=`"));
        assert!(why("/48000/", "/0/").contains("only L8"));
    }

    #[test]
    fn a_name_cannot_break_the_line_or_the_screen() {
        let bad = Session {
            name: "a\r\nm=audio 1\u{1b}[2J\u{202E}b".into(),
            ..session()
        };
        assert_eq!(Session::read(&bad.write()).unwrap().name, "am=audio 1[2Jb");
        assert_eq!(plain(&"x".repeat(500)).len(), NAME);
    }
}
