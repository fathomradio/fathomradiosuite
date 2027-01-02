// SPDX-License-Identifier: GPL-2.0-or-later

//! XML-RPC CAT over a plain TCP socket on loopback.
//!
//! The methods are `rig.get_vfo`, `rig.set_frequency`, `rig.get_mode`,
//! `rig.set_mode`, and `rig.get_info`. PTT uses `rig.get_ptt` and
//! `rig.set_ptt`, and both are refused while the session is passive.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};

use crate::{require_loopback, CONNECT_TIMEOUT, IO_TIMEOUT};

/// One XML-RPC parameter.
#[derive(Clone, Copy)]
pub enum XmlParam<'a> {
    /// A number, sent as `<double>`.
    Double(f64),
    /// Text, sent as `<string>`.
    String(&'a str),
    /// An integer, sent as `<i4>`.
    Int(i32),
}

/// Read the VFO frequency in hertz.
///
/// # Errors
///
/// The server did not return a number.
pub fn get_vfo_hz(stream: &mut (impl Read + Write)) -> Result<f64, String> {
    let text = call(stream, "rig.get_vfo", None)?;
    parse_hz(&text)
}

/// Set the VFO frequency in hertz.
///
/// # Errors
///
/// The server rejected the call.
pub fn set_frequency_hz(stream: &mut (impl Read + Write), hz: f64) -> Result<(), String> {
    let _ = call(stream, "rig.set_frequency", Some(XmlParam::Double(hz)))?;
    Ok(())
}

/// Mode name of the current VFO.
///
/// # Errors
///
/// The server rejected the call.
pub fn get_mode(stream: &mut (impl Read + Write)) -> Result<String, String> {
    Ok(call(stream, "rig.get_mode", None)?.trim().to_string())
}

/// Set the mode by the name the server lists.
///
/// # Errors
///
/// The server rejected the call.
pub fn set_mode(stream: &mut (impl Read + Write), mode: &str) -> Result<(), String> {
    let _ = call(stream, "rig.set_mode", Some(XmlParam::String(mode)))?;
    Ok(())
}

/// A short description of the open radio.
///
/// # Errors
///
/// The server rejected the call.
pub fn get_info(stream: &mut (impl Read + Write)) -> Result<String, String> {
    Ok(call(stream, "rig.get_info", None)?.trim().to_string())
}

fn call(
    stream: &mut (impl Read + Write),
    method: &str,
    param: Option<XmlParam<'_>>,
) -> Result<String, String> {
    let xml = exchange(stream, method, param).map_err(|err| err.to_string())?;
    xml_value(&xml)
}

/// Send one request and read the whole answer. An error means that the
/// connection is of no more use: an answer may be lost or still on its way.
fn exchange(
    stream: &mut (impl Read + Write),
    method: &str,
    param: Option<XmlParam<'_>>,
) -> io::Result<String> {
    let body = envelope(method, param);
    let request = format!(
        "POST /RPC2 HTTP/1.1\r\nUser-Agent: Fathom\r\nHost: 127.0.0.1\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(request.as_bytes())?;
    stream.flush()?;
    read_http_body(stream)
}

fn envelope(method: &str, param: Option<XmlParam<'_>>) -> String {
    let params = match param {
        None => "<params></params>".to_string(),
        Some(XmlParam::Double(hz)) => {
            format!("<params><param><value><double>{hz:.0}</double></value></param></params>")
        }
        Some(XmlParam::Int(value)) => {
            format!("<params><param><value><i4>{value}</i4></value></param></params>")
        }
        Some(XmlParam::String(text)) => format!(
            "<params><param><value><string>{}</string></value></param></params>",
            xml_escape(text)
        ),
    };
    format!(
        "<?xml version=\"1.0\"?><methodCall><methodName>{method}</methodName>{params}</methodCall>"
    )
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn parse_hz(text: &str) -> Result<f64, String> {
    let trimmed = text.trim();
    trimmed
        .parse::<f64>()
        .map_err(|_| format!("frequency '{trimmed}'"))
}

/// The first XML-RPC value, or the fault string.
pub fn xml_value(xml: &str) -> Result<String, String> {
    if xml.contains("<fault>") {
        let message = tag_text(xml, "string").unwrap_or_else(|| "XML-RPC fault".into());
        return Err(format!("XML-RPC: {message}"));
    }
    if let Some(text) = tag_text(xml, "string")
        .or_else(|| tag_text(xml, "double"))
        .or_else(|| tag_text(xml, "i4"))
        .or_else(|| tag_text(xml, "int"))
    {
        return Ok(xml_unescape(&text));
    }
    if let Some(text) = untyped_value(xml) {
        return Ok(xml_unescape(text.trim()));
    }
    Err("XML-RPC response has no value".into())
}

fn tag_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(xml[start..end].to_string())
}

/// Every text in a list of values.
fn all_values(xml: &str) -> Vec<String> {
    xml.split("<value>")
        .skip(1)
        .filter_map(|rest| {
            let text = rest.split("</value>").next()?.trim();
            let text = text
                .strip_prefix("<string>")
                .and_then(|text| text.strip_suffix("</string>"))
                .unwrap_or(text);
            (!text.is_empty() && !text.contains('<')).then(|| xml_unescape(text))
        })
        .collect()
}

/// One name for a mode that makers call differently. Another is kept, in
/// capitals.
fn mode_name(raw: &str) -> String {
    let mode = raw.trim().to_ascii_uppercase();
    let same =
        match mode.as_str() {
            "" => "UNKNOWN",
            "CWU" | "CW-U" => "CW",
            "CW-R" | "CW_R" | "CWL" | "CW-L" => "CWR",
            "RTTY-R" | "RTTY_R" => "RTTYR",
            "PKT-USB" | "USB-D" | "USBD" | "USB-DATA" | "D-USB" | "DATA-U" | "DATA-USB"
            | "DIGU" => "PKTUSB",
            "PKT-LSB" | "LSB-D" | "LSBD" | "LSB-DATA" | "D-LSB" | "DATA-L" | "DATA-LSB"
            | "DIGL" => "PKTLSB",
            other => return other.to_string(),
        };
    same.to_string()
}

fn untyped_value(xml: &str) -> Option<&str> {
    let start = xml.find("<value>")? + "<value>".len();
    let rest = xml[start..].trim_start();
    if rest.starts_with('<') {
        return None;
    }
    let end = xml[start..].find("</value>")? + start;
    Some(xml[start..end].trim())
}

fn xml_unescape(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn read_http_body(stream: &mut impl Read) -> io::Result<String> {
    let mut buf = Vec::new();
    let mut tmp = [0_u8; 2048];
    loop {
        if let Some(body) = split_http(&buf) {
            return Ok(body);
        }
        match stream.read(&mut tmp) {
            Ok(0) => {
                if let Some(body) = split_http(&buf).or_else(|| body_until_close(&buf)) {
                    return Ok(body);
                }
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "connection closed",
                ));
            }
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(err)
                if err.kind() == io::ErrorKind::WouldBlock
                    || err.kind() == io::ErrorKind::TimedOut =>
            {
                if let Some(body) = split_http(&buf) {
                    return Ok(body);
                }
                return Err(err);
            }
            Err(err) => return Err(err),
        }
        if buf.len() > 65_536 {
            return Err(io::Error::other("XML-RPC response is too large"));
        }
    }
}

fn body_until_close(buf: &[u8]) -> Option<String> {
    let header_end = buf.windows(4).position(|window| window == b"\r\n\r\n")?;
    Some(String::from_utf8_lossy(&buf[header_end + 4..]).into_owned())
}

fn split_http(buf: &[u8]) -> Option<String> {
    let header_end = buf.windows(4).position(|window| window == b"\r\n\r\n")?;
    let headers = std::str::from_utf8(&buf[..header_end]).ok()?;
    let length = headers.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        if name.eq_ignore_ascii_case("content-length") {
            value.trim().parse::<usize>().ok()
        } else {
            None
        }
    })?;
    let body_at = header_end + 4;
    if buf.len() < body_at + length {
        return None;
    }
    Some(String::from_utf8_lossy(&buf[body_at..body_at + length]).into_owned())
}

/// An XML-RPC CAT session on loopback. It starts passive.
///
/// A connection that was lost, such as a server that was started again, is
/// opened again with the next call.
pub struct XmlRpcCat {
    addr: SocketAddr,
    stream: Option<TcpStream>,
    passive_rx: bool,
}

impl XmlRpcCat {
    /// Connect. The address must be loopback.
    ///
    /// # Errors
    ///
    /// The address is not loopback, or the server does not accept.
    pub fn connect(addr: SocketAddr) -> io::Result<Self> {
        require_loopback(addr)?;
        Ok(Self {
            addr,
            stream: Some(dial(addr)?),
            passive_rx: true,
        })
    }

    /// One call. On a connection that the server closed it is made once more
    /// on a new one, unless it would key the radio.
    fn call(&mut self, method: &str, param: Option<XmlParam<'_>>) -> Result<String, String> {
        xml_value(&self.call_xml(method, param)?)
    }

    fn call_xml(&mut self, method: &str, param: Option<XmlParam<'_>>) -> Result<String, String> {
        let keys = method == "rig.set_ptt" && !matches!(param, Some(XmlParam::Int(0)));
        let mut again = self.stream.is_some() && !keys;
        loop {
            let mut stream = match self.stream.take() {
                Some(stream) => stream,
                None => dial(self.addr).map_err(|err| err.to_string())?,
            };
            match exchange(&mut stream, method, param) {
                Ok(xml) => {
                    self.stream = Some(stream);
                    return Ok(xml);
                }
                Err(err) if again && !is_wait(&err) => again = false,
                Err(err) => return Err(err.to_string()),
            }
        }
    }

    /// Passive receive refuses PTT methods.
    pub fn set_passive_rx(&mut self, passive: bool) {
        self.passive_rx = passive;
    }

    /// Whether PTT methods are refused.
    #[must_use]
    pub fn is_passive_rx(&self) -> bool {
        self.passive_rx
    }

    /// Arm transmit.
    pub fn arm_transmit(&mut self) {
        self.passive_rx = false;
    }

    /// VFO frequency in hertz.
    ///
    /// # Errors
    ///
    /// The server did not answer.
    pub fn frequency_hz(&mut self) -> Result<f64, String> {
        parse_hz(&self.call("rig.get_vfo", None)?)
    }

    /// Set the VFO.
    ///
    /// # Errors
    ///
    /// The server rejected the call.
    pub fn set_frequency_hz(&mut self, hz: f64) -> Result<(), String> {
        self.call("rig.set_frequency", Some(XmlParam::Double(hz)))?;
        Ok(())
    }

    /// Current mode, by the name the suite uses for it. The server has the
    /// names of the radio's maker, such as `CW-R` or `USB-D`.
    ///
    /// # Errors
    ///
    /// The server rejected the call.
    pub fn mode(&mut self) -> Result<String, String> {
        Ok(mode_name(&self.call("rig.get_mode", None)?))
    }

    /// Set the mode. The server is sent its own name for it.
    ///
    /// # Errors
    ///
    /// The radio has no such mode, or the server rejected the call.
    pub fn set_mode(&mut self, mode: &str) -> Result<(), String> {
        let name = self.own_name(mode)?;
        self.call("rig.set_mode", Some(XmlParam::String(&name)))?;
        Ok(())
    }

    /// Set the dial, then the mode when one is given. A mode that the radio
    /// does not have is refused before the dial moves.
    ///
    /// # Errors
    ///
    /// The radio has no such mode, or the server rejected a call.
    pub fn tune(&mut self, hz: f64, mode: Option<&str>) -> Result<(), String> {
        let name = mode.map(|mode| self.own_name(mode)).transpose()?;
        self.set_frequency_hz(hz)?;
        if let Some(name) = name {
            self.call("rig.set_mode", Some(XmlParam::String(&name)))?;
        }
        Ok(())
    }

    /// The server's name for `mode`. One without a list gets it as it is.
    fn own_name(&mut self, mode: &str) -> Result<String, String> {
        let list = match self.call_xml("rig.get_modes", None)? {
            xml if xml.contains("<fault>") => Vec::new(),
            xml => all_values(&xml),
        };
        if list.is_empty() || list.iter().any(|own| own == mode) {
            return Ok(mode.into());
        }
        let wanted = mode_name(mode);
        list.into_iter()
            .find(|own| mode_name(own) == wanted)
            .ok_or_else(|| format!("the radio has no mode {mode}"))
    }

    /// Radio description.
    ///
    /// # Errors
    ///
    /// The server rejected the call.
    pub fn info(&mut self) -> Result<String, String> {
        Ok(self.call("rig.get_info", None)?.trim().to_string())
    }

    /// PTT state. Refused while passive, before a request is written.
    ///
    /// # Errors
    ///
    /// The session is passive, or the server rejected the call.
    pub fn ptt(&mut self) -> Result<bool, String> {
        if self.passive_rx {
            return Err(passive_error());
        }
        let text = self.call("rig.get_ptt", None)?;
        Ok(text.trim() != "0")
    }

    /// Key or unkey. Refused while passive, before a request is written.
    ///
    /// # Errors
    ///
    /// The session is passive, or the server rejected the call.
    pub fn set_ptt(&mut self, on: bool) -> Result<(), String> {
        if self.passive_rx {
            return Err(passive_error());
        }
        self.call("rig.set_ptt", Some(XmlParam::Int(i32::from(on))))?;
        Ok(())
    }
}

fn dial(addr: SocketAddr) -> io::Result<TcpStream> {
    let stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)?;
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

/// The server is there, and did not answer in time.
fn is_wait(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

fn passive_error() -> String {
    "passive receive does not send PTT".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_string_frequency_and_a_double_and_a_fault() {
        let hz = xml_value(
            "<methodResponse><params><param><value><string>14025000</string></value></param></params></methodResponse>",
        )
        .unwrap();
        assert!((parse_hz(&hz).unwrap() - 14_025_000.0).abs() < 1.0);
        let echoed = xml_value("<value><double>7000000.0</double></value>").unwrap();
        assert!((parse_hz(&echoed).unwrap() - 7_000_000.0).abs() < 1.0);
        let err = xml_value(
            "<methodResponse><fault><value><struct><member><name>faultString</name><value><string>no such method</string></value></member></struct></value></fault></methodResponse>",
        )
        .unwrap_err();
        assert!(err.contains("no such method"), "{err}");
    }

    #[test]
    fn passive_receive_does_not_write_ptt() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let request = String::from_utf8_lossy(&buf[..n]).into_owned();
            let body = "<methodResponse><params><param><value><string>14025000</string></value></param></params></methodResponse>";
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            request
        });
        let mut radio = XmlRpcCat::connect(addr).unwrap();
        assert!(radio.is_passive_rx());
        assert!(radio.set_ptt(true).is_err());
        assert!((radio.frequency_hz().unwrap() - 14_025_000.0).abs() < 1.0);
        let request = server.join().unwrap();
        assert!(request.contains("rig.get_vfo"), "{request}");
        assert!(!request.contains("rig.set_ptt"), "{request}");
        assert!(!request.contains("rig.get_ptt"), "{request}");
    }

    /// Answers one call on each connection, then closes it. Returns the
    /// methods it was asked for.
    fn one_call_each(answers: usize) -> (SocketAddr, std::thread::JoinHandle<Vec<String>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for stream in listener.incoming().flatten().take(answers) {
                let mut stream = stream;
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                asked.push(tag_text(&request, "methodName").unwrap_or_default());
                let body = "<value><string>14025000</string></value>";
                let length = body.len();
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{body}"
                );
            }
            asked
        });
        (addr, server)
    }

    #[test]
    fn a_lost_connection_is_opened_again() {
        let (addr, server) = one_call_each(3);
        let mut radio = XmlRpcCat::connect(addr).unwrap();
        radio.arm_transmit();
        radio.frequency_hz().unwrap();
        radio.mode().unwrap();
        radio.set_ptt(false).unwrap();
        let asked = server.join().unwrap();
        assert_eq!(asked, ["rig.get_vfo", "rig.get_mode", "rig.set_ptt"]);
    }

    #[test]
    fn a_mode_goes_to_the_server_by_its_own_name() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut sent = Vec::new();
            let mut buf = [0u8; 2048];
            while let Ok(n @ 1..) = stream.read(&mut buf) {
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                let method = tag_text(&request, "methodName").unwrap_or_default();
                let body = match method.as_str() {
                    "rig.get_modes" => "<params><param><value><array><data><value>USB</value><value><string>CW-R</string></value><value>USB-D</value></data></array></value></param></params>",
                    "rig.get_mode" => "<value>CW-R</value>",
                    _ => "<value><i4>0</i4></value>",
                };
                if method.starts_with("rig.set") {
                    let value = tag_text(&request, "string").or(tag_text(&request, "double"));
                    sent.push(value.unwrap_or_default());
                }
                let length = body.len();
                let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n{body}");
                stream.write_all(answer.as_bytes()).unwrap();
            }
            sent
        });
        let mut radio = XmlRpcCat::connect(addr).unwrap();
        radio.tune(7_030_000.0, Some("CWR")).unwrap();
        radio.set_mode("PKTUSB").unwrap();
        assert_eq!(radio.mode().unwrap(), "CWR");
        // The dial does not move for a mode that is not there.
        assert!(radio.tune(14_030_000.0, Some("FM")).is_err());
        drop(radio);
        assert_eq!(server.join().unwrap(), ["7030000", "CW-R", "USB-D"]);
    }

    #[test]
    fn a_key_is_not_sent_twice() {
        let (addr, server) = one_call_each(2);
        let mut radio = XmlRpcCat::connect(addr).unwrap();
        radio.arm_transmit();
        radio.frequency_hz().unwrap();
        assert!(radio.set_ptt(true).is_err());
        radio.frequency_hz().unwrap();
        assert_eq!(server.join().unwrap(), ["rig.get_vfo", "rig.get_vfo"]);
    }

    #[test]
    fn a_public_address_is_refused() {
        let addr = "192.0.2.9:12345".parse().unwrap();
        assert!(XmlRpcCat::connect(addr).is_err());
    }
}
