//! flrig's XML-RPC server, over a plain TCP socket.
//!
//! flrig documents the current VFO as:
//! * `rig.get_vfo` (`s:n`) — frequency in hertz, returned as a string
//! * `rig.set_frequency` (`d:d`) — set that VFO; the argument is an XML-RPC double, in hertz
//! * `rig.get_mode` (`s:n`) — mode name of the current VFO (`CW`, `CW-R`, `USB`, …)
//! * `rig.set_mode` (`i:s`) — set that mode by the name flrig lists for the radio
//! * `rig.get_info` (`s:n`) — a short description of the open radio
//!
//! The pitch offset stays in the decoder. This module only moves the VFO and reads the mode.

use std::io::{Read, Write};

pub enum XmlParam<'a> {
    Double(f64),
    String(&'a str),
}

pub fn get_vfo_hz(stream: &mut (impl Read + Write)) -> Result<f64, String> {
    let text = call(stream, "rig.get_vfo", None)?;
    parse_hz(&text)
}

pub fn set_frequency_hz(stream: &mut (impl Read + Write), hz: f64) -> Result<(), String> {
    let _ = call(stream, "rig.set_frequency", Some(XmlParam::Double(hz)))?;
    Ok(())
}

pub fn get_mode(stream: &mut (impl Read + Write)) -> Result<String, String> {
    Ok(call(stream, "rig.get_mode", None)?.trim().to_string())
}

pub fn set_mode(stream: &mut (impl Read + Write), mode: &str) -> Result<(), String> {
    let _ = call(stream, "rig.set_mode", Some(XmlParam::String(mode)))?;
    Ok(())
}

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
        "POST /RPC2 HTTP/1.1\r\nUser-Agent: Fathom\r\nHost: flrig\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: keep-alive\r\n\r\n{body}",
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
        .map_err(|_| format!("flrig frequency '{trimmed}'"))
}

/// The first XML-RPC value, or the fault string when flrig rejected the call.
pub fn xml_value(xml: &str) -> Result<String, String> {
    if xml.contains("<fault>") {
        let message = tag_text(xml, "string").unwrap_or_else(|| "flrig XML-RPC fault".into());
        return Err(format!("flrig: {message}"));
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
    Err("flrig XML-RPC response has no value".into())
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
                // An HTTP/1.0-style server may send no Content-Length and
                // mark the end of the body by closing the socket. The next
                // call then finds the socket closed and opens a new one.
                if let Some(body) = split_http(&buf).or_else(|| body_until_close(&buf)) {
                    return Ok(body);
                }
                return Err("connection closed".into());
            }
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(err)
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::TimedOut =>
            {
                if let Some(body) = split_http(&buf) {
                    return Ok(body);
                }
                return Err(err.to_string());
            }
            Err(err) => return Err(err.to_string()),
        }
        if buf.len() > 65_536 {
            return Err("flrig XML-RPC response is too large".into());
        }
    }
}

/// The whole body of a response that ended with the connection.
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
}
