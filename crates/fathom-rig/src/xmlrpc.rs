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
    let body = envelope(method, param);
    let request = format!(
        "POST /RPC2 HTTP/1.1\r\nUser-Agent: Fathom\r\nHost: 127.0.0.1\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{body}",
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|err| err.to_string())?;
    stream.flush().ok();
    let xml = read_http_body(stream)?;
    xml_value(&xml)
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

fn read_http_body(stream: &mut impl Read) -> Result<String, String> {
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
                return Err("connection closed".into());
            }
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(err)
                if err.kind() == io::ErrorKind::WouldBlock
                    || err.kind() == io::ErrorKind::TimedOut =>
            {
                if let Some(body) = split_http(&buf) {
                    return Ok(body);
                }
                return Err(err.to_string());
            }
            Err(err) => return Err(err.to_string()),
        }
        if buf.len() > 65_536 {
            return Err("XML-RPC response is too large".into());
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
pub struct XmlRpcCat {
    stream: TcpStream,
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
        let stream = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT)?;
        stream.set_read_timeout(Some(IO_TIMEOUT))?;
        stream.set_write_timeout(Some(IO_TIMEOUT))?;
        stream.set_nodelay(true)?;
        Ok(Self {
            stream,
            passive_rx: true,
        })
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
        get_vfo_hz(&mut self.stream)
    }

    /// Set the VFO.
    ///
    /// # Errors
    ///
    /// The server rejected the call.
    pub fn set_frequency_hz(&mut self, hz: f64) -> Result<(), String> {
        set_frequency_hz(&mut self.stream, hz)
    }

    /// Current mode name.
    ///
    /// # Errors
    ///
    /// The server rejected the call.
    pub fn mode(&mut self) -> Result<String, String> {
        get_mode(&mut self.stream)
    }

    /// Set the mode name.
    ///
    /// # Errors
    ///
    /// The server rejected the call.
    pub fn set_mode(&mut self, mode: &str) -> Result<(), String> {
        set_mode(&mut self.stream, mode)
    }

    /// Radio description.
    ///
    /// # Errors
    ///
    /// The server rejected the call.
    pub fn info(&mut self) -> Result<String, String> {
        get_info(&mut self.stream)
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
        let text = call(&mut self.stream, "rig.get_ptt", None)?;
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
        let _ = call(
            &mut self.stream,
            "rig.set_ptt",
            Some(XmlParam::Int(i32::from(on))),
        )?;
        Ok(())
    }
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

    #[test]
    fn a_public_address_is_refused() {
        let addr = "192.0.2.9:12345".parse().unwrap();
        assert!(XmlRpcCat::connect(addr).is_err());
    }
}
