//! Typed text to frames.
//!
//! From the js8 crate by Pieter Ibelings (<https://github.com/ibelinp/js8>),
//! copyright 2026, under the MIT License in `LICENSE-js8`. Section numbers are
//! those of its `JS8_SPEC.md`.
//!
//! That code follows `varicode.cpp` of github.com/js8call/jsc, copyright 2018 Jordan
//! Sherer and 2026 JS8Call (Official), under the MIT License in `LICENSE-jsc`.

use std::sync::OnceLock;

use crate::frame::{Frame, DATA, FIRST, LAST};
use fancy_regex::{Captures, Regex};

use crate::checksum::checksum16;
use crate::data::pack_data;
use crate::fields::*;
use crate::frames::pack_compound_frame;

struct Patterns {
    directed: Regex,
    heartbeat: Regex,
    compound: Regex,
    grid: Regex,
    base_call: Regex,
    compound_call_start: Regex,
    alnum_mix: Regex,
}

/// PCRE's ASCII `\s` and `\b`.
fn ascii(p: &str) -> String {
    p.replace(r"\s", r"[ \t\n\x0B\x0C\r]").replace(
        r"\b",
        r"(?:(?<=[A-Za-z0-9_])(?![A-Za-z0-9_])|(?<![A-Za-z0-9_])(?=[A-Za-z0-9_]))",
    )
}

fn patterns() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| {
        let callsign = r"(?P<callsign>[@]?[A-Z0-9/]+)";
        let cmd = r"(?P<cmd>\s?(?:AGN[?]|QSL[?]|HW CPY[?]|MSG TO[:]|SNR[?]|INFO[?]|GRID[?]|STATUS[?]|QUERY MSGS[?]|HEARING[?]|(?:(?:STATUS|HEARING|QUERY CALL|QUERY MSGS|QUERY|CMD|MSG|NACK|ACK|73|YES|NO|HEARTBEAT SNR|SNR|QSL|RR|SK|FB|INFO|GRID|DIT DIT)(?=[ ]|$))|[?> ]))?";
        let grid_opt = r"(?P<grid>\s?[A-R]{2}[0-9]{2})?";
        let num = r"(?P<num>(?<=SNR)\s?[-+]?(?:3[01]|[0-2]?[0-9]))?";
        let compound_call = r"(?P<callsign>(?:[@]?|\b)(?P<extended>[A-Z0-9\/@][A-Z0-9\/]{0,2}[\/]?[A-Z0-9\/]{0,3}[\/]?[A-Z0-9\/]{0,3})\b)";
        let re = |p: String| Regex::new(&ascii(&p)).expect("valid pattern");
        Patterns {
            directed: re(format!("^{callsign}{cmd}{num}")),
            heartbeat: re(r"^\s*(?P<callsign>[@](?:ALLCALL|HB)\s+)?(?P<type>CQ CQ CQ|CQ DX|CQ QRP|CQ CONTEST|CQ FIELD|CQ FD|CQ CQ|CQ|HB|HEARTBEAT(?!\s+SNR))(?:\s(?P<grid>[A-R]{2}[0-9]{2}))?\b".into()),
            compound: re(format!(r"^\s*[`]{callsign}(?P<extra>{grid_opt}{cmd}{num})")),
            grid: re(r"(?P<grid>[A-X]{2}[0-9]{2}(?:[A-X]{2}(?:[0-9]{2})?)*)+".into()),
            base_call: re(r"(?P<callsign>\b(?P<base>([0-9A-Z])?([0-9A-Z])([0-9])([A-Z])?([A-Z])?([A-Z])?)(?P<portable>[/][P])?\b)".into()),
            compound_call_start: re(format!("^{compound_call}")),
            alnum_mix: re("[0-9][A-Z]|[A-Z][0-9]".into()),
        }
    })
}

fn caps<'t>(rx: &Regex, s: &'t str) -> Option<Captures<'t>> {
    rx.captures(s).ok().flatten()
}

fn group<'t>(c: &Captures<'t>, name: &str) -> &'t str {
    c.name(name).map_or("", |m| m.as_str())
}

fn matches(rx: &Regex, s: &str) -> bool {
    rx.is_match(s).unwrap_or(false)
}

/// The first match covers all of `s`.
fn full(rx: &Regex, s: &str) -> bool {
    matches!(rx.find(s), Ok(Some(m)) if m.start() == 0 && m.end() == s.len())
}

fn is_group(c: &str) -> bool {
    GROUPS.contains(&c)
}

fn valid_compound(c: &str) -> bool {
    if c.replace('/', "").chars().count() > 9 {
        return false;
    }
    if let Some(i) = c.find('/') {
        return !is_group(&c[..i]);
    }
    if c.starts_with('@') {
        return true;
    }
    c.chars().count() > 2 && matches(&patterns().alnum_mix, c)
}

/// (valid, compound), as JS8Call's `isValidCallsign`.
fn is_valid_callsign(c: &str) -> (bool, bool) {
    let p = patterns();
    if is_group(c) {
        return (true, false);
    }
    if full(&p.base_call, c) {
        return (c.chars().count() > 2 && matches(&p.alnum_mix, c), false);
    }
    if full(&p.compound_call_start, c) {
        let v = valid_compound(c);
        return (v, v);
    }
    (false, false)
}

fn is_compound_callsign(c: &str) -> bool {
    let p = patterns();
    if is_group(c) && !c.starts_with('@') {
        return false;
    }
    if full(&p.base_call, c) {
        return false;
    }
    full(&p.compound_call_start, c) && valid_compound(c)
}

/// Command code, including the three faux commands JS8Call allows.
fn cmd_code(cmd: &str) -> Option<i32> {
    match cmd {
        " HEARTBEAT" | " HB" | " CQ" => Some(-1),
        _ => command_code(cmd).map(i32::from),
    }
}

fn pack_num_str(num: &str) -> (u32, bool) {
    if num.is_empty() {
        return (0, false);
    }
    let (v, ok) = match num.parse::<i32>() {
        Ok(v) => (v, true),
        Err(_) => (0, false),
    };
    ((v.clamp(-30, 31) + 31) as u32, ok)
}

fn heartbeat_message(text: &str, mycall: &str) -> Option<(u128, usize)> {
    let c = caps(&patterns().heartbeat, text)?;
    if mycall.is_empty() {
        return None;
    }
    let grid = group(&c, "grid");
    let kind = group(&c, "type");
    let mut packed = NMAXGRID;
    if grid.len() == 4 && matches(&patterns().grid, grid) {
        packed = pack_grid(grid).unwrap_or(NMAXGRID);
    }
    let mut bits3 = 0;
    if kind.starts_with("CQ") {
        packed |= 1 << 15;
        bits3 = CQS.iter().position(|q| *q == kind).unwrap_or(0) as u8;
    }
    let f = pack_compound_frame(mycall, 0, packed, bits3)?;
    Some((f, c.get(0).unwrap().end()))
}

/// The frame (if it packs) and how much of `text` it covers.
fn compound_message(text: &str) -> Option<(Option<u128>, usize)> {
    let c = caps(&patterns().compound, text)?;
    let call = group(&c, "callsign");
    let (grid, cmd, num) = (group(&c, "grid"), group(&c, "cmd"), group(&c, "num").trim());
    if call.is_empty() {
        return None;
    }
    let (mut ftype, mut extra) = (1, NMAXGRID);
    if let (false, Some(code)) = (cmd.is_empty(), cmd_code(cmd)) {
        extra = NUSERGRID + pack_cmd(code as u8, pack_num_str(num).0);
        ftype = 2;
    } else if !grid.is_empty() {
        extra = pack_grid(grid).unwrap_or(NMAXGRID);
    }
    Some((
        pack_compound_frame(call, ftype, extra, 0),
        c.get(0).unwrap().end(),
    ))
}

#[derive(Default)]
struct Directed {
    frame: u128,
    n: usize,
    to: String,
    to_compound: bool,
    cmd: &'static str,
    num: String,
}

fn directed_message(text: &str, mycall: &str) -> Directed {
    let mut out = Directed::default();
    let Some(c) = caps(&patterns().directed, text) else {
        return out;
    };
    let from = if is_compound_callsign(mycall) {
        "<....>"
    } else {
        mycall
    };
    let (mut to, cmd, num) = (group(&c, "callsign"), group(&c, "cmd"), group(&c, "num"));
    if cmd.is_empty() {
        return out;
    }
    let (valid, to_compound) = is_valid_callsign(to);
    if to == mycall || !valid {
        return out;
    }
    out.to = to.to_string();
    out.to_compound = to_compound;
    if to_compound {
        to = "<....>";
    }
    if cmd_code(cmd).is_none() && cmd_code(cmd.trim()).is_none() {
        return out;
    }
    let (inum, ok) = pack_num_str(num.trim());
    if ok {
        out.num = num.to_string();
    }
    let (Some((f, fp)), Some((t, tp))) = (pack_callsign28(from), pack_callsign28(to)) else {
        return out;
    };
    let mut code = 0u8;
    // The trimmed spelling wins when both are commands, as in JS8Call.
    for spelling in [cmd, cmd.trim()] {
        if let Some(s) = command_spelling(spelling) {
            out.cmd = s;
            code = command_code(s).unwrap();
        }
    }
    let v64 = (3u128 << 61) | ((f as u128) << 33) | ((t as u128) << 5) | (code as u128 % 32);
    let rem8 = (((fp as u32) << 7) + ((tp as u32) << 6) + inum) & 0xFF;
    out.frame = (v64 << 8) | rem8 as u128;
    out.n = c.get(0).unwrap().end();
    out
}

/// Byte offset of the `n`-th character.
fn char_offset(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map_or(s.len(), |(i, _)| i)
}

const BUFFERED_CMDS: [u8; 8] = [5, 9, 10, 11, 12, 13, 15, 24];

fn is_buffered(code: u8) -> bool {
    BUFFERED_CMDS.contains(&code)
}

/// The frames for one typed message, in order. Text that names no station gets
/// the own call in front. Only four characters of the grid are sent.
#[must_use]
pub fn frames_for(mycall: &str, mygrid: &str, text: &str, normal: bool) -> Vec<Frame> {
    let mut line = text.to_uppercase();
    let mygrid: String = mygrid.chars().take(4).collect();
    let my_compound = is_compound_callsign(mycall);
    let mut frames: Vec<Frame> = Vec::new();
    let (mut has_directed, mut has_data) = (false, false);

    // Drop our own callsign from the front.
    if line.starts_with(&format!("{mycall}:")) || line.starts_with(&format!("{mycall} ")) {
        line = line[mycall.len() + 1..].trim_start().to_string();
    }

    let frame = Frame::new;
    while !line.is_empty() {
        let hb = heartbeat_message(&line, mycall);
        let cmp = compound_message(&line);
        let d = directed_message(&line, mycall);
        let likely_data = frames.is_empty() && d.to.is_empty() && hb.is_none() && cmp.is_none();
        if likely_data && !line.contains(mycall) {
            line = format!("{mycall}: {line}");
        }
        let (dat, m, fast) = pack_data(&line, normal);
        let fresh = !has_directed && !has_data;

        if let (true, Some((f, l))) = (fresh, hb) {
            frames.push(frame(f, 0));
            line = line[l..].to_string();
        } else if let (true, Some((f, o))) = (fresh, cmp.filter(|&(_, o)| o > 0)) {
            if let Some(f) = f {
                frames.push(frame(f, 0));
            }
            line = line[o..].to_string();
        } else if fresh && d.n > 0 {
            has_directed = true;
            if my_compound || d.to_compound {
                // Our call and/or theirs does not fit a directed frame: send
                // `MYCALL GRID` and `TO CMD NUM` as two compound frames.
                let de = format!("`{mycall} {mygrid}");
                let to = format!("`{}{}{}", d.to, d.cmd, d.num);
                // Without a grid the first one would read as a command.
                let own = if mygrid.is_empty() {
                    pack_compound_frame(mycall, 1, NMAXGRID, 0)
                } else {
                    compound_message(&de).and_then(|(f, _)| f)
                };
                let other = compound_message(&to).and_then(|(f, _)| f);
                frames.extend(own.into_iter().chain(other).map(|f| frame(f, 0)));
            } else {
                frames.push(frame(d.frame, 0));
            }
            line = line[d.n..].to_string();
            let code = command_code(d.cmd);
            let buffered = code.is_some_and(|c| d.cmd.contains(' ') || is_buffered(c));
            if buffered && !line.is_empty() {
                line = line.trim_start().to_string();
                if code.is_some_and(|code| code != 15) && code.is_some_and(is_buffered) {
                    line = format!("{line} {}", checksum16(&line));
                }
            }
        } else if m > 0 {
            has_data = true;
            frames.push(frame(dat, if fast { DATA } else { 0 }));
            line = line[char_offset(&line, m)..].to_string();
        } else {
            break; // nothing fits (JS8Call would loop forever here)
        }
    }
    if let Some(f) = frames.first_mut() {
        f.flags |= FIRST;
    }
    if let Some(f) = frames.last_mut() {
        f.flags |= LAST;
    }
    frames
}
