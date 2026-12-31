use fathomdigital_core::{ModeDecoder, ModeEncoder, ModeError, ModeFamily, ModeInfo, ModeStatus};

use crate::ale::{AleDecoder, AleEncoder};
use crate::ax100::{Ax100Decoder, Ax100Encoder};
use crate::ft::{FtDecoder, FtEncoder, FtMode, USUAL_HZ};
use crate::funcube::{FuncubeDecoder, FuncubeEncoder};
use crate::hades::{HadesDecoder, HadesEncoder};
use crate::hell::HellKind;
use crate::jt::{Jt, JtDecoder, JtEncoder};
use crate::packet::audio::{PacketDecoder, PacketEncoder, PacketSpeed};
use crate::pocsag::{PocsagDecoder, PocsagEncoder, PocsagSpeed};
use crate::psk::{PskConfig, PskDecoder, PskEncoder, PskSpeed};
use crate::rtty::{RttyConfig, RttyDecoder, RttyEncoder, RttySpeed};
use crate::sitor::{SitorConfig, SitorDecoder, SitorEncoder};
use crate::tones::{Tones, TonesConfig, TonesDecoder, TonesEncoder};
use crate::wspr::{WsprDecoder, WsprEncoder};

const fn m(
    id: &'static str,
    family: ModeFamily,
    name: &'static str,
    status: ModeStatus,
    nominal_bandwidth_hz: f32,
    spec: &'static str,
) -> ModeInfo {
    ModeInfo {
        id,
        family,
        name,
        status,
        nominal_bandwidth_hz,
        spec,
    }
}

/// Every operator-facing mode this application intends to cover.
///
/// CW is not in this list. Morse stays in FathomCW. Bandwidth figures are
/// nominal waterfall widths. Exact tone tables arrive with each codec and
/// its golden vectors. See `docs/modes-roadmap.md`.
#[must_use]
pub fn catalog() -> &'static [ModeInfo] {
    CATALOG
}

const CATALOG: &[ModeInfo] = &[
    m(
        "ft8",
        ModeFamily::WeakSignal,
        "FT8",
        ModeStatus::InTree,
        50.0,
        "Franke, Somerville, Taylor, QEX Jul/Aug 2020",
    ),
    m(
        "ft4",
        ModeFamily::WeakSignal,
        "FT4",
        ModeStatus::InTree,
        90.0,
        "Franke, Somerville, Taylor, QEX Jul/Aug 2020",
    ),
    m(
        "wspr",
        ModeFamily::WeakSignal,
        "WSPR",
        ModeStatus::InTree,
        6.0,
        "Talbot, The WSPR Coding Process, 2009",
    ),
    m(
        "jt65-a",
        ModeFamily::WeakSignal,
        "JT65A",
        ModeStatus::InTree,
        178.0,
        "Taylor, The JT65 Communications Protocol, 2005",
    ),
    m(
        "jt65-b",
        ModeFamily::WeakSignal,
        "JT65B",
        ModeStatus::InTree,
        353.0,
        "Taylor, The JT65 Communications Protocol, 2005",
    ),
    m(
        "jt65-c",
        ModeFamily::WeakSignal,
        "JT65C",
        ModeStatus::InTree,
        703.0,
        "Taylor, The JT65 Communications Protocol, 2005",
    ),
    m(
        "jt9-a",
        ModeFamily::WeakSignal,
        "JT9A",
        ModeStatus::InTree,
        16.0,
        "Talbot, The JT9 Coding Process, 2016",
    ),
    m(
        "jt9-b",
        ModeFamily::WeakSignal,
        "JT9B",
        ModeStatus::InTree,
        30.0,
        "Talbot, The JT9 Coding Process, 2016",
    ),
    m(
        "jt9-c",
        ModeFamily::WeakSignal,
        "JT9C",
        ModeStatus::InTree,
        57.0,
        "Talbot, The JT9 Coding Process, 2016",
    ),
    m(
        "jt9-d",
        ModeFamily::WeakSignal,
        "JT9D",
        ModeStatus::InTree,
        113.0,
        "Talbot, The JT9 Coding Process, 2016",
    ),
    m(
        "jt9-e",
        ModeFamily::WeakSignal,
        "JT9E",
        ModeStatus::InTree,
        224.0,
        "Talbot, The JT9 Coding Process, 2016",
    ),
    m(
        "jt9-f",
        ModeFamily::WeakSignal,
        "JT9F",
        ModeStatus::InTree,
        446.0,
        "Talbot, The JT9 Coding Process, 2016",
    ),
    m(
        "jt9-g",
        ModeFamily::WeakSignal,
        "JT9G",
        ModeStatus::InTree,
        891.0,
        "Talbot, The JT9 Coding Process, 2016",
    ),
    m(
        "jt9-h",
        ModeFamily::WeakSignal,
        "JT9H",
        ModeStatus::InTree,
        1_780.0,
        "Talbot, The JT9 Coding Process, 2016",
    ),
    m(
        "fst4",
        ModeFamily::WeakSignal,
        "FST4",
        ModeStatus::Planned,
        50.0,
        "Franke and Taylor, FST4; T/R 15-1800 s",
    ),
    m(
        "fst4w",
        ModeFamily::WeakSignal,
        "FST4W",
        ModeStatus::Planned,
        6.0,
        "Franke and Taylor, FST4W beacon",
    ),
    m(
        "q65",
        ModeFamily::WeakSignal,
        "Q65",
        ModeStatus::Planned,
        200.0,
        "Q65; submodes A-E, T/R 15-300 s",
    ),
    m(
        "msk144",
        ModeFamily::WeakSignal,
        "MSK144",
        ModeStatus::Planned,
        2400.0,
        "MSK144 meteor-scatter protocol",
    ),
    m(
        "jt4-a",
        ModeFamily::WeakSignal,
        "JT4A",
        ModeStatus::InTree,
        18.0,
        "Talbot, The JT4 Coding Process, 2009",
    ),
    m(
        "jt4-b",
        ModeFamily::WeakSignal,
        "JT4B",
        ModeStatus::InTree,
        31.0,
        "Talbot, The JT4 Coding Process, 2009",
    ),
    m(
        "jt4-c",
        ModeFamily::WeakSignal,
        "JT4C",
        ModeStatus::InTree,
        57.0,
        "Talbot, The JT4 Coding Process, 2009",
    ),
    m(
        "jt4-d",
        ModeFamily::WeakSignal,
        "JT4D",
        ModeStatus::InTree,
        122.0,
        "Talbot, The JT4 Coding Process, 2009",
    ),
    m(
        "jt4-e",
        ModeFamily::WeakSignal,
        "JT4E",
        ModeStatus::InTree,
        241.0,
        "Talbot, The JT4 Coding Process, 2009",
    ),
    m(
        "jt4-f",
        ModeFamily::WeakSignal,
        "JT4F",
        ModeStatus::InTree,
        477.0,
        "Talbot, The JT4 Coding Process, 2009",
    ),
    m(
        "jt4-g",
        ModeFamily::WeakSignal,
        "JT4G",
        ModeStatus::InTree,
        949.0,
        "Talbot, The JT4 Coding Process, 2009",
    ),
    m(
        "echo",
        ModeFamily::WeakSignal,
        "Echo",
        ModeStatus::Planned,
        50.0,
        "EME echo measurement",
    ),
    m(
        "js8-slow",
        ModeFamily::WeakSignal,
        "JS8 Slow",
        ModeStatus::InTree,
        25.0,
        "js8 project by Pieter Ibelings, JS8_SPEC.md",
    ),
    m(
        "js8-normal",
        ModeFamily::WeakSignal,
        "JS8 Normal",
        ModeStatus::InTree,
        50.0,
        "js8 project by Pieter Ibelings, JS8_SPEC.md",
    ),
    m(
        "js8-fast",
        ModeFamily::WeakSignal,
        "JS8 Fast",
        ModeStatus::InTree,
        80.0,
        "js8 project by Pieter Ibelings, JS8_SPEC.md",
    ),
    m(
        "js8-turbo",
        ModeFamily::WeakSignal,
        "JS8 Turbo",
        ModeStatus::InTree,
        160.0,
        "js8 project by Pieter Ibelings, JS8_SPEC.md",
    ),
    m(
        "psk31",
        ModeFamily::Keyboard,
        "PSK31",
        ModeStatus::InTree,
        31.0,
        "ITU-R M.2034, 31.25 baud BPSK, Varicode",
    ),
    m(
        "psk63",
        ModeFamily::Keyboard,
        "PSK63",
        ModeStatus::InTree,
        63.0,
        "PSK31 family, 62.5 baud",
    ),
    m(
        "psk125",
        ModeFamily::Keyboard,
        "PSK125",
        ModeStatus::InTree,
        125.0,
        "PSK31 family, 125 baud",
    ),
    m(
        "psk250",
        ModeFamily::Keyboard,
        "PSK250",
        ModeStatus::InTree,
        250.0,
        "PSK31 family, 250 baud",
    ),
    m(
        "psk500",
        ModeFamily::Keyboard,
        "PSK500",
        ModeStatus::InTree,
        500.0,
        "PSK31 family, 500 baud",
    ),
    m(
        "qpsk31",
        ModeFamily::Keyboard,
        "QPSK31",
        ModeStatus::InTree,
        31.0,
        "ITU-R M.2034, 31.25 baud QPSK, K=5 code",
    ),
    m(
        "qpsk63",
        ModeFamily::Keyboard,
        "QPSK63",
        ModeStatus::InTree,
        63.0,
        "QPSK, 62.5 baud",
    ),
    m(
        "qpsk125",
        ModeFamily::Keyboard,
        "QPSK125",
        ModeStatus::InTree,
        125.0,
        "QPSK, 125 baud",
    ),
    m(
        "qpsk250",
        ModeFamily::Keyboard,
        "QPSK250",
        ModeStatus::InTree,
        250.0,
        "QPSK, 250 baud",
    ),
    m(
        "qpsk500",
        ModeFamily::Keyboard,
        "QPSK500",
        ModeStatus::InTree,
        500.0,
        "QPSK, 500 baud",
    ),
    m(
        "8psk125",
        ModeFamily::Keyboard,
        "8PSK125",
        ModeStatus::Planned,
        125.0,
        "8PSK keyboard mode, 125 baud",
    ),
    m(
        "8psk250",
        ModeFamily::Keyboard,
        "8PSK250",
        ModeStatus::Planned,
        250.0,
        "8PSK keyboard mode, 250 baud",
    ),
    m(
        "8psk500",
        ModeFamily::Keyboard,
        "8PSK500",
        ModeStatus::Planned,
        500.0,
        "8PSK keyboard mode, 500 baud",
    ),
    m(
        "8psk1000",
        ModeFamily::Keyboard,
        "8PSK1000",
        ModeStatus::Planned,
        1000.0,
        "8PSK keyboard mode, 1000 baud",
    ),
    m(
        "rtty-45",
        ModeFamily::Keyboard,
        "RTTY 45",
        ModeStatus::InTree,
        250.0,
        "ITU-T S.1 (ITA2), 45.45 baud, 170 Hz shift",
    ),
    m(
        "rtty-50",
        ModeFamily::Keyboard,
        "RTTY 50",
        ModeStatus::InTree,
        250.0,
        "ITU-T S.1 (ITA2), 50 baud, 170 Hz shift",
    ),
    m(
        "rtty-75",
        ModeFamily::Keyboard,
        "RTTY 75",
        ModeStatus::InTree,
        250.0,
        "ITU-T S.1 (ITA2), 75 baud, 170 Hz shift",
    ),
    m(
        "olivia-4-125",
        ModeFamily::Keyboard,
        "Olivia 4/125",
        ModeStatus::InTree,
        125.0,
        "Olivia Digital Mode, draft specification",
    ),
    m(
        "olivia-4-250",
        ModeFamily::Keyboard,
        "Olivia 4/250",
        ModeStatus::InTree,
        250.0,
        "Olivia Digital Mode, draft specification",
    ),
    m(
        "olivia-8-250",
        ModeFamily::Keyboard,
        "Olivia 8/250",
        ModeStatus::InTree,
        250.0,
        "Olivia Digital Mode, draft specification",
    ),
    m(
        "olivia-8-500",
        ModeFamily::Keyboard,
        "Olivia 8/500",
        ModeStatus::InTree,
        500.0,
        "Olivia Digital Mode, draft specification",
    ),
    m(
        "olivia-16-500",
        ModeFamily::Keyboard,
        "Olivia 16/500",
        ModeStatus::InTree,
        500.0,
        "Olivia Digital Mode, draft specification",
    ),
    m(
        "olivia-16-1000",
        ModeFamily::Keyboard,
        "Olivia 16/1000",
        ModeStatus::InTree,
        1_000.0,
        "Olivia Digital Mode, draft specification",
    ),
    m(
        "olivia-32-1000",
        ModeFamily::Keyboard,
        "Olivia 32/1000",
        ModeStatus::InTree,
        1_000.0,
        "Olivia Digital Mode, draft specification",
    ),
    m(
        "contestia-4-125",
        ModeFamily::Keyboard,
        "Contestia 4/125",
        ModeStatus::InTree,
        125.0,
        "F1ULT, Contestia et RTTYM",
    ),
    m(
        "contestia-4-250",
        ModeFamily::Keyboard,
        "Contestia 4/250",
        ModeStatus::InTree,
        250.0,
        "F1ULT, Contestia et RTTYM",
    ),
    m(
        "contestia-8-250",
        ModeFamily::Keyboard,
        "Contestia 8/250",
        ModeStatus::InTree,
        250.0,
        "F1ULT, Contestia et RTTYM",
    ),
    m(
        "contestia-8-500",
        ModeFamily::Keyboard,
        "Contestia 8/500",
        ModeStatus::InTree,
        500.0,
        "F1ULT, Contestia et RTTYM",
    ),
    m(
        "contestia-16-500",
        ModeFamily::Keyboard,
        "Contestia 16/500",
        ModeStatus::InTree,
        500.0,
        "F1ULT, Contestia et RTTYM",
    ),
    m(
        "contestia-16-1000",
        ModeFamily::Keyboard,
        "Contestia 16/1000",
        ModeStatus::InTree,
        1_000.0,
        "F1ULT, Contestia et RTTYM",
    ),
    m(
        "contestia-32-1000",
        ModeFamily::Keyboard,
        "Contestia 32/1000",
        ModeStatus::InTree,
        1_000.0,
        "F1ULT, Contestia et RTTYM",
    ),
    m(
        "mfsk4",
        ModeFamily::Keyboard,
        "MFSK4",
        ModeStatus::InTree,
        125.0,
        "Greenman and Porcino, MFSK16",
    ),
    m(
        "mfsk8",
        ModeFamily::Keyboard,
        "MFSK8",
        ModeStatus::InTree,
        316.0,
        "Greenman and Porcino, MFSK16",
    ),
    m(
        "mfsk11",
        ModeFamily::Keyboard,
        "MFSK11",
        ModeStatus::InTree,
        172.0,
        "Greenman and Porcino, MFSK16",
    ),
    m(
        "mfsk16",
        ModeFamily::Keyboard,
        "MFSK16",
        ModeStatus::InTree,
        316.0,
        "Greenman and Porcino, MFSK16",
    ),
    m(
        "mfsk22",
        ModeFamily::Keyboard,
        "MFSK22",
        ModeStatus::InTree,
        345.0,
        "Greenman and Porcino, MFSK16",
    ),
    m(
        "mfsk31",
        ModeFamily::Keyboard,
        "MFSK31",
        ModeStatus::InTree,
        250.0,
        "Greenman and Porcino, MFSK16",
    ),
    m(
        "mfsk32",
        ModeFamily::Keyboard,
        "MFSK32",
        ModeStatus::InTree,
        500.0,
        "Greenman and Porcino, MFSK16",
    ),
    m(
        "mfsk64",
        ModeFamily::Keyboard,
        "MFSK64",
        ModeStatus::InTree,
        1000.0,
        "Greenman and Porcino, MFSK16",
    ),
    m(
        "dominoex-4",
        ModeFamily::Keyboard,
        "DominoEX 4",
        ModeStatus::InTree,
        173.0,
        "Greenman, DominoEX Technical Information",
    ),
    m(
        "dominoex-5",
        ModeFamily::Keyboard,
        "DominoEX 5",
        ModeStatus::InTree,
        244.0,
        "Greenman, DominoEX Technical Information",
    ),
    m(
        "dominoex-8",
        ModeFamily::Keyboard,
        "DominoEX 8",
        ModeStatus::InTree,
        346.0,
        "Greenman, DominoEX Technical Information",
    ),
    m(
        "dominoex-11",
        ModeFamily::Keyboard,
        "DominoEX 11",
        ModeStatus::InTree,
        262.0,
        "Greenman, DominoEX Technical Information",
    ),
    m(
        "dominoex-16",
        ModeFamily::Keyboard,
        "DominoEX 16",
        ModeStatus::InTree,
        355.0,
        "Greenman, DominoEX Technical Information",
    ),
    m(
        "dominoex-22",
        ModeFamily::Keyboard,
        "DominoEX 22",
        ModeStatus::InTree,
        524.0,
        "Greenman, DominoEX Technical Information",
    ),
    m(
        "thor-4",
        ModeFamily::Keyboard,
        "THOR 4",
        ModeStatus::InTree,
        173.0,
        "Greenman, DominoEX Technical Information",
    ),
    m(
        "thor-5",
        ModeFamily::Keyboard,
        "THOR 5",
        ModeStatus::InTree,
        244.0,
        "Greenman, DominoEX Technical Information",
    ),
    m(
        "thor-8",
        ModeFamily::Keyboard,
        "THOR 8",
        ModeStatus::InTree,
        346.0,
        "Greenman, DominoEX Technical Information",
    ),
    m(
        "thor-11",
        ModeFamily::Keyboard,
        "THOR 11",
        ModeStatus::InTree,
        262.0,
        "Greenman, DominoEX Technical Information",
    ),
    m(
        "thor-16",
        ModeFamily::Keyboard,
        "THOR 16",
        ModeStatus::InTree,
        355.0,
        "Greenman, DominoEX Technical Information",
    ),
    m(
        "thor-22",
        ModeFamily::Keyboard,
        "THOR 22",
        ModeStatus::InTree,
        524.0,
        "Greenman, DominoEX Technical Information",
    ),
    m(
        "mt63-500-short",
        ModeFamily::Keyboard,
        "MT63 500 short",
        ModeStatus::InTree,
        500.0,
        "Jalocha, MT63 (its program, GPL-2.0-or-later)",
    ),
    m(
        "mt63-500-long",
        ModeFamily::Keyboard,
        "MT63 500 long",
        ModeStatus::InTree,
        500.0,
        "Jalocha, MT63 (its program, GPL-2.0-or-later)",
    ),
    m(
        "mt63-1000-short",
        ModeFamily::Keyboard,
        "MT63 1000 short",
        ModeStatus::InTree,
        1_000.0,
        "Jalocha, MT63 (its program, GPL-2.0-or-later)",
    ),
    m(
        "mt63-1000-long",
        ModeFamily::Keyboard,
        "MT63 1000 long",
        ModeStatus::InTree,
        1_000.0,
        "Jalocha, MT63 (its program, GPL-2.0-or-later)",
    ),
    m(
        "mt63-2000-short",
        ModeFamily::Keyboard,
        "MT63 2000 short",
        ModeStatus::InTree,
        2_000.0,
        "Jalocha, MT63 (its program, GPL-2.0-or-later)",
    ),
    m(
        "mt63-2000-long",
        ModeFamily::Keyboard,
        "MT63 2000 long",
        ModeStatus::InTree,
        2_000.0,
        "Jalocha, MT63 (its program, GPL-2.0-or-later)",
    ),
    m(
        "hell",
        ModeFamily::Keyboard,
        "Feld-Hell",
        ModeStatus::InTree,
        245.0,
        "Greenman, Hellschreiber Modes, 1998; font is original",
    ),
    m(
        "hell-smt",
        ModeFamily::Keyboard,
        "S/MT-Hell",
        ModeStatus::InTree,
        180.0,
        "Greenman, Hellschreiber Modes, 1998; font is original",
    ),
    m(
        "hell-cmt",
        ModeFamily::Keyboard,
        "C/MT-Hell",
        ModeStatus::InTree,
        200.0,
        "Greenman, Hellschreiber Modes, 1998; font is original",
    ),
    m(
        "ifkp",
        ModeFamily::Keyboard,
        "IFKP",
        ModeStatus::Planned,
        300.0,
        "Wassilieff, IFKP",
    ),
    m(
        "fsq",
        ModeFamily::Keyboard,
        "FSQ",
        ModeStatus::Planned,
        300.0,
        "Wassilieff, FSQ",
    ),
    m(
        "sstv-martin",
        ModeFamily::Image,
        "SSTV Martin",
        ModeStatus::InTree,
        2400.0,
        "Dayton SSTV mode paper, 2000",
    ),
    m(
        "sstv-scottie",
        ModeFamily::Image,
        "SSTV Scottie",
        ModeStatus::InTree,
        2400.0,
        "Dayton SSTV mode paper, 2000",
    ),
    m(
        "sstv-robot",
        ModeFamily::Image,
        "SSTV Robot",
        ModeStatus::InTree,
        2400.0,
        "Dayton SSTV mode paper, 2000",
    ),
    m(
        "sstv-pd",
        ModeFamily::Image,
        "SSTV PD",
        ModeStatus::InTree,
        2400.0,
        "Dayton SSTV mode paper, 2000",
    ),
    m(
        "sstv-pasokon",
        ModeFamily::Image,
        "SSTV Pasokon",
        ModeStatus::InTree,
        2400.0,
        "Dayton SSTV mode paper, 2000",
    ),
    m(
        "sstv-fax480",
        ModeFamily::Image,
        "FAX480",
        ModeStatus::InTree,
        2400.0,
        "Dayton SSTV mode paper, 2000",
    ),
    m(
        "sstv-mmsstv",
        ModeFamily::Image,
        "SSTV MP, MR and ML",
        ModeStatus::InTree,
        2400.0,
        "Image Communication on Short Waves, OK2MNM",
    ),
    m(
        "sstv-wraase",
        ModeFamily::Image,
        "SSTV Wraase",
        ModeStatus::InTree,
        2400.0,
        "Dayton SSTV mode paper, 2000",
    ),
    m(
        "hamdrm",
        ModeFamily::Image,
        "HamDRM",
        ModeStatus::Planned,
        2500.0,
        "ETSI ES 201 980, amateur parameter sets",
    ),
    m(
        "winlink-b2f",
        ModeFamily::Winlink,
        "Winlink B2F",
        ModeStatus::InTree,
        0.0,
        "Winlink B2F message format",
    ),
    m(
        "ax25",
        ModeFamily::Winlink,
        "AX.25",
        ModeStatus::Planned,
        0.0,
        "TAPR AX.25 2.2",
    ),
    m(
        "packet-300",
        ModeFamily::Winlink,
        "Packet 300",
        ModeStatus::InTree,
        500.0,
        "AX.25 2.2, 300 baud, 200 Hz shift",
    ),
    m(
        "packet-1200",
        ModeFamily::Winlink,
        "Packet 1200",
        ModeStatus::InTree,
        2000.0,
        "AX.25 2.2, Bell 202 tones, 1200 baud",
    ),
    m(
        "packet-9600",
        ModeFamily::Winlink,
        "Packet 9600",
        ModeStatus::InTree,
        20000.0,
        "G3RUH, 9600 Baud Packet Radio Modem Design (1988)",
    ),
    m(
        "packet-19200",
        ModeFamily::Winlink,
        "Packet 19200",
        ModeStatus::InTree,
        40000.0,
        "G3RUH, 9600 Baud Packet Radio Modem Design (1988)",
    ),
    m(
        "fsk-1200",
        ModeFamily::Winlink,
        "FSK 1200",
        ModeStatus::InTree,
        3000.0,
        "AX.25 2.2, FSK 1200 baud",
    ),
    m(
        "fsk-2400",
        ModeFamily::Winlink,
        "FSK 2400",
        ModeStatus::InTree,
        5000.0,
        "AX.25 2.2, FSK 2400 baud",
    ),
    m(
        "fsk-4800",
        ModeFamily::Winlink,
        "FSK 4800",
        ModeStatus::InTree,
        10000.0,
        "G3RUH, 9600 Baud Packet Radio Modem Design (1988)",
    ),
    m(
        "bpsk-1200",
        ModeFamily::Winlink,
        "BPSK 1200",
        ModeStatus::InTree,
        2100.0,
        "G3RUH, The Shape of Bits to Come (1991)",
    ),
    m(
        "bpsk-2400",
        ModeFamily::Winlink,
        "BPSK 2400",
        ModeStatus::InTree,
        4200.0,
        "G3RUH, The Shape of Bits to Come (1991)",
    ),
    m(
        "ardop",
        ModeFamily::Winlink,
        "ARDOP",
        ModeStatus::FathomModem,
        2500.0,
        "Session here; waveform in FathomModem",
    ),
    m(
        "vara-bridge",
        ModeFamily::Winlink,
        "VARA bridge",
        ModeStatus::ExternalTnc,
        0.0,
        "External VARA TNC over TCP",
    ),
    m(
        "pactor-bridge",
        ModeFamily::Winlink,
        "PACTOR bridge",
        ModeStatus::ExternalTnc,
        0.0,
        "External PACTOR TNC over TCP",
    ),
    m(
        "clover-bridge",
        ModeFamily::Winlink,
        "CLOVER bridge",
        ModeStatus::ExternalTnc,
        0.0,
        "External CLOVER TNC over TCP",
    ),
    m(
        "gtor-bridge",
        ModeFamily::Winlink,
        "G-TOR bridge",
        ModeStatus::ExternalTnc,
        0.0,
        "External G-TOR TNC over TCP",
    ),
    m(
        "navtex",
        ModeFamily::Utility,
        "NAVTEX",
        ModeStatus::InTree,
        300.0,
        "ITU-R M.540",
    ),
    m(
        "sitor-b",
        ModeFamily::Utility,
        "SITOR-B",
        ModeStatus::InTree,
        300.0,
        "ITU-R M.476",
    ),
    m(
        "ale-2g",
        ModeFamily::Utility,
        "ALE 2G",
        ModeStatus::InTree,
        2000.0,
        "NTIA Report 96-327",
    ),
    m(
        "ax100",
        ModeFamily::Utility,
        "AX.100 telemetry",
        ModeStatus::InTree,
        9600.0,
        "GomSpace, NanoCom AX100 Manual, 3.13.0",
    ),
    m(
        "hades",
        ModeFamily::Utility,
        "HADES telemetry",
        ModeStatus::InTree,
        3600.0,
        "AMSAT-EA, HADES-L Transmissions Description, 1.1",
    ),
    m(
        "funcube",
        ModeFamily::Utility,
        "FUNcube telemetry",
        ModeStatus::InTree,
        2000.0,
        "FUNcube-1 Downlink Data, issue 1.0",
    ),
    m(
        "wefax",
        ModeFamily::Utility,
        "Weather fax",
        ModeStatus::InTree,
        2600.0,
        "WMO-No. 386",
    ),
    m(
        "pocsag",
        ModeFamily::Utility,
        "POCSAG",
        ModeStatus::InTree,
        0.0,
        "ITU-R M.584",
    ),
    m(
        "wwv",
        ModeFamily::Utility,
        "WWV and WWVH",
        ModeStatus::InTree,
        2_400.0,
        "NIST SP 250-67",
    ),
    m(
        "freedv",
        ModeFamily::Voice,
        "FreeDV",
        ModeStatus::InTree,
        975.0,
        "RADE codec, second version, BSD-2-Clause",
    ),
];

/// Open the decoder for a catalog mode with its usual parameters, or say why
/// there is none.
pub fn open_decoder(id: &str) -> Result<Box<dyn ModeDecoder>, ModeError> {
    if let Some(speed) = rtty_speed(id) {
        return Ok(Box::new(RttyDecoder::new(RttyConfig::new(speed))));
    }
    if let Some(config) = psk_config(id) {
        return Ok(Box::new(PskDecoder::new(config)));
    }
    if let Some(config) = tones_config(id) {
        return Ok(Box::new(TonesDecoder::new(config)));
    }
    if let Some(mode) = ft_mode(id) {
        return Ok(Box::new(FtDecoder::new(mode)));
    }
    if id == "wspr" {
        return Ok(Box::new(WsprDecoder::default()));
    }
    if let Some(mode) = jt_mode(id) {
        return Ok(Box::new(JtDecoder::new(mode)));
    }
    if let Some(id) = sitor_id(id) {
        return Ok(Box::new(SitorDecoder::named(id, SitorConfig::default())));
    }
    if id == "pocsag" {
        return Ok(Box::new(PocsagDecoder::default()));
    }
    if id == "ale-2g" {
        return Ok(Box::new(AleDecoder::default()));
    }
    if id == "funcube" {
        return Ok(Box::new(FuncubeDecoder::default()));
    }
    if id == "ax100" {
        return Ok(Box::new(Ax100Decoder::default()));
    }
    if id == "hades" {
        return Ok(Box::new(HadesDecoder::default()));
    }
    match packet_speed(id) {
        Some(speed) => Ok(Box::new(PacketDecoder::new(speed))),
        None => Err(no_codec(id)),
    }
}

/// Open the encoder for a catalog mode with its usual parameters, or say why
/// there is none.
pub fn open_encoder(id: &str) -> Result<Box<dyn ModeEncoder>, ModeError> {
    if let Some(speed) = rtty_speed(id) {
        return Ok(Box::new(RttyEncoder::new(RttyConfig::new(speed))));
    }
    if let Some(config) = psk_config(id) {
        return Ok(Box::new(PskEncoder::new(config)));
    }
    if let Some(config) = tones_config(id) {
        return Ok(Box::new(TonesEncoder::new(config)));
    }
    if let Some(mode) = ft_mode(id) {
        return Ok(Box::new(FtEncoder::new(mode, USUAL_HZ)));
    }
    if id == "wspr" {
        return Ok(Box::new(WsprEncoder::default()));
    }
    if let Some(mode) = jt_mode(id) {
        return Ok(Box::new(JtEncoder::new(mode, mode.usual_hz())));
    }
    if let Some(id) = sitor_id(id) {
        return Ok(Box::new(SitorEncoder::new(id, SitorConfig::default())));
    }
    if id == "pocsag" {
        let speed = PocsagSpeed::Baud1200;
        return Ok(Box::new(PocsagEncoder { speed }));
    }
    if id == "ale-2g" {
        return Ok(Box::new(AleEncoder));
    }
    if id == "funcube" {
        return Ok(Box::new(FuncubeEncoder::default()));
    }
    if id == "ax100" {
        return Ok(Box::new(Ax100Encoder::default()));
    }
    if id == "hades" {
        return Ok(Box::new(HadesEncoder::default()));
    }
    match packet_speed(id) {
        Some(speed) => Ok(Box::new(PacketEncoder::new(speed))),
        None => Err(no_codec(id)),
    }
}

/// Speed of an RTTY row.
#[must_use]
pub fn rtty_speed(id: &str) -> Option<RttySpeed> {
    RttySpeed::ALL.into_iter().find(|speed| speed.id() == id)
}

/// Usual parameters of a PSK or QPSK row.
#[must_use]
pub fn psk_config(id: &str) -> Option<PskConfig> {
    PskSpeed::ALL
        .into_iter()
        .flat_map(|speed| [false, true].map(|quadrature| PskConfig::new(speed, quadrature)))
        .find(|config| config.id() == id)
}

/// Usual parameters of a DominoEX, THOR, MFSK, Olivia, Contestia or MT63 row.
#[must_use]
pub fn tones_config(id: &str) -> Option<TonesConfig> {
    let mode = Tones::ALL.into_iter().find(|mode| mode.id == id)?;
    Some(TonesConfig::new(mode))
}

/// Mode of the FT8, FT4 and JS8 rows.
#[must_use]
pub fn ft_mode(id: &str) -> Option<FtMode> {
    let all = FtMode::ALL.into_iter().chain(FtMode::JS8);
    all.into_iter().find(|mode| mode.id() == id)
}

/// Mode of the JT65, JT9 and JT4 rows.
#[must_use]
pub fn jt_mode(id: &str) -> Option<Jt> {
    Jt::ALL.into_iter().find(|mode| mode.id == id)
}

fn sitor_id(id: &str) -> Option<&'static str> {
    ["sitor-b", "navtex"].into_iter().find(|known| *known == id)
}

/// Whether a mode carries text. Pictures, charts, time signals, speech and
/// letters that are read by eye have receivers of their own, and Winlink
/// messages have no signal of their own.
#[must_use]
pub fn has_text(info: &ModeInfo) -> bool {
    ![ModeFamily::Image, ModeFamily::Voice].contains(&info.family)
        && !["wwv", "wefax", "winlink-b2f"].contains(&info.id)
        && HellKind::named(info.id).is_none()
}

/// Speed of a packet audio row.
#[must_use]
pub fn packet_speed(id: &str) -> Option<PacketSpeed> {
    PacketSpeed::ALL.into_iter().find(|speed| speed.id() == id)
}

fn no_codec(id: &str) -> ModeError {
    match CATALOG.iter().find(|mode| mode.id == id) {
        None => ModeError::Unknown(id.to_string()),
        Some(info) => match info.status {
            ModeStatus::ExternalTnc => ModeError::ExternalOnly(id.to_string()),
            ModeStatus::FathomModem => ModeError::ModemOnly(id.to_string()),
            ModeStatus::InTree if !has_text(info) => {
                ModeError::Message(format!("{id} does not carry text"))
            }
            ModeStatus::Planned | ModeStatus::InTree => ModeError::NotImplemented(id.to_string()),
        },
    }
}
