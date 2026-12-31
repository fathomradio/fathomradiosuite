//! One frame and its meaning.
//!
//! From the js8 crate by Pieter Ibelings (<https://github.com/ibelinp/js8>),
//! copyright 2026, under the MIT License in `LICENSE-js8`. Section numbers are
//! those of its `JS8_SPEC.md`.

use crate::frame::Frame;

use crate::data::unpack_data;
use crate::fields::*;

/// What one frame says, field by field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A heartbeat (`CALL: @HB HEARTBEAT GRID`) or a CQ
    /// (`CALL: @ALLCALL CQ DX GRID`).
    Heartbeat {
        /// The sending station, e.g. `K1ABC` or `VE7/K1ABC`.
        call: String,
        /// The CQ variant, one of `CQS`; `None` for a plain
        /// heartbeat.
        cq: Option<&'static str>,
        /// 4-character Maidenhead grid; empty if none was sent.
        grid: String,
    },
    /// A callsign that does not fit the directed format (e.g. `VE7/K1ABC`),
    /// sent ahead of the frame it belongs to.
    Compound {
        /// The callsign, e.g. `VE7/K1ABC`.
        call: String,
        /// Its grid with a leading space (`" EM73"`), or empty.
        extra: String,
    },
    /// The second half of a directed message involving a compound callsign:
    /// the recipient and the command.
    CompoundDirected {
        /// The recipient, e.g. `J1Y` or `VE7/J1Y`.
        call: String,
        /// The command and number as shown, e.g. `" SNR -12"`, or a grid.
        extra: String,
    },
    /// A command from one station to another: `FROM: TO CMD [NUM]`.
    Directed {
        /// Sender; `<....>` when the real callsign was sent in a compound
        /// frame just before.
        from: String,
        /// Recipient: a callsign or a group such as `@ALLCALL`.
        to: String,
        /// The command as JS8Call shows it, with its leading space where it
        /// has one, e.g. `" SNR"`, `" ACK"`, `"?"`. `" "` means free text
        /// follows in data frames.
        cmd: &'static str,
        /// The number, if one was sent: an SNR such as `"-05"` for ` SNR`
        /// and ` HEARTBEAT SNR`, otherwise a plain number such as `"12"`.
        num: Option<String>,
    },
    /// Free text; the text itself is in [`Said::text`].
    Data,
}

/// A decoded frame: what kind it is, and the text JS8Call would show for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    /// The fields, for an app that wants to act on them (e.g. reply to an
    /// SNR query or plot a grid).
    pub kind: Kind,
    /// The frame as JS8Call displays it, trailing space included. The
    /// frames of one message joined in order give the message's text; see
    /// [`Assembler`](crate::Assembler).
    pub text: String,
}

const MASK28: u128 = (1 << 28) - 1;
const MASK50: u128 = (1 << 50) - 1;

/// Shared layout of heartbeat and compound frames:
/// `[3 type][50 alnum][11 = num16 >> 5]` + `[5 = num16 & 31][3 bits3]`.
pub(crate) fn pack_compound_frame(
    callsign: &str,
    ftype: u8,
    num16: u32,
    bits3: u8,
) -> Option<u128> {
    let c = pack_alnum50(callsign);
    if c == 0 || ftype == 3 || ftype == 4 {
        return None;
    }
    let v64 = ((ftype as u128) << 61) | ((c as u128) << 11) | ((num16 as u128 >> 5) & 0x7FF);
    let rem8 = (((num16 & 31) << 3) | (bits3 as u32 & 7)) as u128;
    Some((v64 << 8) | rem8)
}

fn unpack_compound_frame(v: u128) -> Option<(u8, String, u32, u8)> {
    let (v64, rem8) = (v >> 8, (v & 0xFF) as u32);
    let ftype = (v64 >> 61) as u8;
    if ftype == 3 || ftype == 4 {
        return None;
    }
    let call = unpack_alnum50(((v64 >> 11) & MASK50) as u64);
    let num16 = (((v64 as u32 & 0x7FF) << 5) | (rem8 >> 3)) & 0xFFFF;
    Some((ftype, call, num16, (rem8 & 7) as u8))
}

fn unpack_heartbeat(v: u128) -> Option<Said> {
    let (ftype, call, num, bits3) = unpack_compound_frame(v)?;
    if ftype != 0 {
        return None;
    }
    let cq = (num & (1 << 15) != 0).then_some(CQS[bits3 as usize]);
    let grid = unpack_grid(num & 0x7FFF);
    let what = match cq {
        Some(c) => format!("@ALLCALL {c}"),
        None => "@HB HEARTBEAT".to_string(),
    };
    let text = format!("{call}: {what} {grid} ");
    Some(Said {
        kind: Kind::Heartbeat { call, cq, grid },
        text,
    })
}

fn unpack_compound(v: u128) -> Option<Said> {
    let (ftype, call, extra, _) = unpack_compound_frame(v)?;
    if ftype != 1 && ftype != 2 {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    if extra <= NBASEGRID {
        parts.push(format!(" {}", unpack_grid(extra)));
    } else if (NUSERGRID..NMAXGRID).contains(&extra) {
        let (code, n) = unpack_cmd(extra - NUSERGRID);
        parts.push(
            CMD_NAMES
                .get(code as usize)
                .copied()
                .unwrap_or("")
                .to_string(),
        );
        if SNR_CMDS.contains(&code) {
            parts.push(format_snr(n as i32 - 31));
        }
    }
    let extra = parts.join(" ");
    if ftype == 1 {
        let text = format!("{call}: ");
        Some(Said {
            kind: Kind::Compound { call, extra },
            text,
        })
    } else {
        let text = format!("{call}{extra} ");
        Some(Said {
            kind: Kind::CompoundDirected { call, extra },
            text,
        })
    }
}

fn unpack_directed(v: u128) -> Option<Said> {
    let (v64, extra) = (v >> 8, (v & 0xFF) as u32);
    if v64 >> 61 != 3 {
        return None;
    }
    let from = unpack_callsign28(((v64 >> 33) & MASK28) as u32, extra & 0x80 != 0);
    let to = unpack_callsign28(((v64 >> 5) & MASK28) as u32, extra & 0x40 != 0);
    let code = (v64 & 31) as u8;
    let cmd = CMD_NAMES[code as usize];
    let n = extra % 64;
    let num = (n != 0).then(|| {
        if SNR_CMDS.contains(&code) {
            format_snr(n as i32 - 31)
        } else {
            (n as i32 - 31).to_string()
        }
    });
    let text = match &num {
        Some(num) => format!("{from}: {to}{cmd} {num} "),
        None => format!("{from}: {to}{cmd} "),
    };
    Some(Said {
        kind: Kind::Directed { from, to, cmd, num },
        text,
    })
}

/// §4.10  What a frame says, trying the types in JS8Call's order. Every
/// frame decodes as something.
pub fn read(frame: Frame) -> Said {
    let v = frame.bits;
    let data = |text| Said {
        kind: Kind::Data,
        text,
    };
    if frame.is_data() {
        return data(unpack_data(v, true).unwrap_or_default());
    }
    if let Some(text) = unpack_data(v, false) {
        return data(text);
    }
    unpack_heartbeat(v)
        .or_else(|| unpack_compound(v))
        .or_else(|| unpack_directed(v))
        .expect("types 000-011 all decode")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_frame_says_something() {
        let mut bits = 1u128;
        for n in 0..200_000u32 {
            bits = bits
                .wrapping_mul(0x2360_ed05_1fc6_5da4_4385_df64_9fcc_f645)
                .wrapping_add(1);
            read(Frame::new(bits >> 50, (n % 8) as u8));
        }
    }
}
