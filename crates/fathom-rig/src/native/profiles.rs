// SPDX-License-Identifier: GPL-2.0-or-later AND LGPL-2.1-or-later
//
// CI-V addresses, mode codes, command forms and tuning ranges are taken from
// Hamlib 5.0.0~git (2d459f237fd7), https://github.com/Hamlib/Hamlib, and written
// as Rust tables here: rigs/icom/icom_defs.h, ic*.c and xiegu.c, rigs/kenwood/kenwood.c,
// k2.c, k3.c, ts*.c, tx500.c, qmx.c and flex6xxx.c, rigs/yaesu/newcat.c, ft*.c and ftx1/. The FTDX101 rows
// follow Yaesu's CAT manual 1912-D.
//
// The notice of those Hamlib files:
//
//   Copyright (C) 2000 Frank Singleton
//   Copyright (C) 2000-2016 Stephane Fillod
//   Copyright (C) 2000-2004 Juergen Rinas
//   Copyright (C) 2006 Kent Hill
//   Copyright (C) 2007-2013 Nate Bargmann
//   Copyright (C) 2008-2010 Terry Embry
//   Copyright (C) 2009-2010 Alessandro Zummo
//   Copyright (C) 2013 Steve Conklin
//   Copyright (C) 2015 David Fannin
//   Copyright (C) 2015 Bill Somerville
//   Copyright (C) 2016-2021 Michael Black
//   Copyright (C) 2020-2026 Mikael Nousiainen
//   Copyright (C) 2025 Terrell Deppe
//   Copyright (C) 2025 Jeremy Miller
//   Adapted in part by J. Watson
//
//   This library is free software; you can redistribute it and/or
//   modify it under the terms of the GNU Lesser General Public
//   License as published by the Free Software Foundation; either
//   version 2.1 of the License, or (at your option) any later version.
//
//   This library is distributed in the hope that it will be useful,
//   but WITHOUT ANY WARRANTY; without even the implied warranty of
//   MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
//   Lesser General Public License for more details.
//
//   You should have received a copy of the GNU Lesser General Public
//   License along with this library; if not, write to the Free Software
//   Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301  USA

//! The radios that FathomRig speaks to, as one table.

/// How frequency and mode travel to a radio and back.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Protocol {
    /// Packed BCD between FE FE and FD, from the radio's usual address.
    Civ { address: u8 },
    /// Text commands that end with a semicolon.
    Text {
        /// Digits in a frequency. None when the radio's own reply has to show
        /// whether it is eight or nine, before anything is written.
        digits: Option<usize>,
        mode: ModeCommand,
    },
}

/// The text command that carries the mode of the main dial.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ModeCommand {
    Md,
    Md0,
    Om0,
    /// Frequency and mode of VFO A in one command.
    Sf0,
}

/// The operations available for an explicitly selected profile.
#[derive(Debug)]
pub struct Profile {
    pub model: Model,
    pub id: &'static str,
    pub protocol: Protocol,
    pub modes: &'static [(&'static str, u8)],
    pub second_dial: bool,
    pub max_hz: u64,
}

/// Experimental profiles. The name selects a protocol, never a detected identity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Model {
    Ic7300,
    Ic7300Mk2,
    Ic705,
    Ic718,
    Ic746Pro,
    Ic756ProIii,
    Ic7000,
    Ic7100,
    Ic7200,
    Ic7410,
    Ic7600,
    Ic7610,
    Ic7700,
    Ic7760,
    Ic7800,
    Ic7850,
    Ic9100,
    Ic9700,
    Ts480,
    Ts590S,
    Ts590Sg,
    Ts890S,
    Ts990S,
    Ts2000,
    FtDx10,
    FtDx101,
    Ft710,
    Ft891,
    Ft991A,
    Ftx1,
    Ft450,
    Ft950,
    Ft2000,
    FtDx1200,
    FtDx3000,
    FtDx5000,
    K2,
    K3,
    K3S,
    K4,
    Kx2,
    Kx3,
    X108G,
    X5105,
    X6100,
    X6200,
    G90,
    Ts570,
    Ts870s,
    Tx500,
    Qmx,
    Flex6000,
}

/// Text radios with the plain set of modes.
const KENWOOD: &[(&str, u8)] = &[
    ("LSB", 1),
    ("USB", 2),
    ("CW", 3),
    ("FM", 4),
    ("AM", 5),
    ("FSK", 6),
    ("CWR", 7),
    ("FSKR", 9),
];
/// TS-890S. Hamlib.
const TS890: &[(&str, u8)] = &[
    ("LSB", 1),
    ("USB", 2),
    ("CW", 3),
    ("FM", 4),
    ("AM", 5),
    ("FSK", 6),
    ("CWR", 7),
    ("FSKR", 9),
    ("PSK", 10),
    ("PSKR", 11),
    ("DATAL", 12),
    ("DATAU", 13),
    ("DATAFM", 14),
    ("DATAAM", 15),
];
/// TS-990S, with its three data inputs. Hamlib.
const TS990: &[(&str, u8)] = &[
    ("LSB", 1),
    ("USB", 2),
    ("CW", 3),
    ("FM", 4),
    ("AM", 5),
    ("FSK", 6),
    ("CWR", 7),
    ("FSKR", 9),
    ("DATAL", 12),
    ("DATAU", 13),
    ("DATAFM", 14),
    ("DATAAM", 15),
    ("DATA2L", 16),
    ("DATA2U", 17),
    ("DATA2FM", 18),
    ("DATA2AM", 19),
    ("DATA3L", 20),
    ("DATA3U", 21),
    ("DATA3FM", 22),
    ("DATA3AM", 23),
];
/// Older MD0 radios. Hamlib.
const YAESU: &[(&str, u8)] = &[
    ("LSB", 1),
    ("USB", 2),
    ("CW", 3),
    ("FM", 4),
    ("AM", 5),
    ("RTTY", 6),
    ("CWR", 7),
    ("DATAL", 8),
    ("RTTYR", 9),
    ("DATAFM", 10),
    ("FMN", 11),
    ("DATAU", 12),
    ("AMN", 13),
];
/// FT-991A.
const FT991A: &[(&str, u8)] = &[
    ("LSB", 1),
    ("USB", 2),
    ("CW", 3),
    ("FM", 4),
    ("AM", 5),
    ("RTTY", 6),
    ("CWR", 7),
    ("DATAL", 8),
    ("RTTYR", 9),
    ("DATAFM", 10),
    ("FMN", 11),
    ("DATAU", 12),
    ("AMN", 13),
    ("C4FM", 14),
];
/// MD0 radios with PSK. FTDX101 CAT manual 1912-D, and Hamlib for the FTX-1.
const YAESU_PSK: &[(&str, u8)] = &[
    ("LSB", 1),
    ("USB", 2),
    ("CW", 3),
    ("FM", 4),
    ("AM", 5),
    ("RTTY", 6),
    ("CWR", 7),
    ("DATAL", 8),
    ("RTTYR", 9),
    ("DATAFM", 10),
    ("FMN", 11),
    ("DATAU", 12),
    ("AMN", 13),
    ("PSK", 14),
    ("DATAFMN", 15),
];
/// FTX-1. Hamlib.
const FTX1: &[(&str, u8)] = &[
    ("LSB", 1),
    ("USB", 2),
    ("CW", 3),
    ("FM", 4),
    ("AM", 5),
    ("RTTY", 6),
    ("CWR", 7),
    ("DATAL", 8),
    ("RTTYR", 9),
    ("DATAFM", 10),
    ("FMN", 11),
    ("DATAU", 12),
    ("AMN", 13),
    ("PSK", 14),
    ("DATAFMN", 15),
    ("C4FMDN", 17),
    ("C4FMVW", 18),
];
/// HF radios.
const ICOM: &[(&str, u8)] = &[
    ("LSB", 0),
    ("USB", 1),
    ("AM", 2),
    ("CW", 3),
    ("RTTY", 4),
    ("FM", 5),
    ("CWR", 7),
    ("RTTYR", 8),
];
/// HF radios without FM. Hamlib.
const ICOM_NO_FM: &[(&str, u8)] = &[
    ("LSB", 0),
    ("USB", 1),
    ("AM", 2),
    ("CW", 3),
    ("RTTY", 4),
    ("CWR", 7),
    ("RTTYR", 8),
];
/// With broadcast FM. Hamlib.
const ICOM_WFM: &[(&str, u8)] = &[
    ("LSB", 0),
    ("USB", 1),
    ("AM", 2),
    ("CW", 3),
    ("RTTY", 4),
    ("FM", 5),
    ("WFM", 6),
    ("CWR", 7),
    ("RTTYR", 8),
];
/// With broadcast FM and D-STAR voice. Hamlib.
const ICOM_DV: &[(&str, u8)] = &[
    ("LSB", 0),
    ("USB", 1),
    ("AM", 2),
    ("CW", 3),
    ("RTTY", 4),
    ("FM", 5),
    ("WFM", 6),
    ("CWR", 7),
    ("RTTYR", 8),
    ("DV", 0x17),
];
/// With D-STAR voice and data. Hamlib.
const ICOM_DD: &[(&str, u8)] = &[
    ("LSB", 0),
    ("USB", 1),
    ("AM", 2),
    ("CW", 3),
    ("RTTY", 4),
    ("FM", 5),
    ("CWR", 7),
    ("RTTYR", 8),
    ("DV", 0x17),
    ("DD", 0x22),
];
/// With PSK. Hamlib.
const ICOM_PSK: &[(&str, u8)] = &[
    ("LSB", 0),
    ("USB", 1),
    ("AM", 2),
    ("CW", 3),
    ("RTTY", 4),
    ("FM", 5),
    ("CWR", 7),
    ("RTTYR", 8),
    ("PSK", 0x12),
    ("PSKR", 0x13),
];
/// K3 and later.
const ELECRAFT: &[(&str, u8)] = &[
    ("LSB", 1),
    ("USB", 2),
    ("CW", 3),
    ("FM", 4),
    ("AM", 5),
    ("DATA", 6),
    ("CWR", 7),
    ("DATAR", 9),
];
/// K2, without FM and AM. Hamlib.
const K2: &[(&str, u8)] = &[
    ("LSB", 1),
    ("USB", 2),
    ("CW", 3),
    ("DATA", 6),
    ("CWR", 7),
    ("DATAR", 9),
];

/// QMX. `MD8` starts tuning the antenna and is no mode. Hamlib.
const QMX: &[(&str, u8)] = &[
    ("LSB", 1),
    ("USB", 2),
    ("CW", 3),
    ("AM", 5),
    ("DATAU", 6),
    ("CWR", 7),
    ("DATAL", 9),
];
/// The CAT port of a FLEX-6000's program. Hamlib.
const FLEX: &[(&str, u8)] = &[
    ("LSB", 1),
    ("USB", 2),
    ("CW", 3),
    ("FM", 4),
    ("AM", 5),
    ("DATAL", 6),
    ("DATAU", 9),
];

const fn text(digits: Option<usize>, mode: ModeCommand) -> Protocol {
    Protocol::Text { digits, mode }
}

pub static PROFILES: &[Profile] = &[
    Profile {
        model: Model::Ic7300,
        id: "ic-7300",
        protocol: Protocol::Civ { address: 0x94 },
        modes: ICOM,
        second_dial: false,
        max_hz: 74_800_000,
    },
    Profile {
        model: Model::Ic7300Mk2,
        id: "ic-7300mk2",
        protocol: Protocol::Civ { address: 0xb6 },
        modes: ICOM,
        second_dial: false,
        max_hz: 74_800_000,
    },
    Profile {
        model: Model::Ic705,
        id: "ic-705",
        protocol: Protocol::Civ { address: 0xa4 },
        modes: ICOM_DV,
        second_dial: false,
        max_hz: 470_000_000,
    },
    Profile {
        model: Model::Ic718,
        id: "ic-718",
        protocol: Protocol::Civ { address: 0x5e },
        modes: ICOM_NO_FM,
        second_dial: false,
        max_hz: 30_000_000,
    },
    Profile {
        model: Model::Ic746Pro,
        id: "ic-746pro",
        protocol: Protocol::Civ { address: 0x66 },
        modes: ICOM,
        second_dial: false,
        max_hz: 174_000_000,
    },
    Profile {
        model: Model::Ic756ProIii,
        id: "ic-756proiii",
        protocol: Protocol::Civ { address: 0x6e },
        modes: ICOM,
        second_dial: false,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ic7000,
        id: "ic-7000",
        protocol: Protocol::Civ { address: 0x70 },
        modes: ICOM_WFM,
        second_dial: false,
        max_hz: 470_000_000,
    },
    Profile {
        model: Model::Ic7100,
        id: "ic-7100",
        protocol: Protocol::Civ { address: 0x88 },
        modes: ICOM_DV,
        second_dial: false,
        max_hz: 480_000_000,
    },
    Profile {
        model: Model::Ic7200,
        id: "ic-7200",
        protocol: Protocol::Civ { address: 0x76 },
        modes: ICOM_NO_FM,
        second_dial: false,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ic7410,
        id: "ic-7410",
        protocol: Protocol::Civ { address: 0x80 },
        modes: ICOM,
        second_dial: false,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ic7600,
        id: "ic-7600",
        protocol: Protocol::Civ { address: 0x7a },
        modes: ICOM_PSK,
        second_dial: false,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ic7610,
        id: "ic-7610",
        protocol: Protocol::Civ { address: 0x98 },
        modes: ICOM_PSK,
        second_dial: false,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ic7700,
        id: "ic-7700",
        protocol: Protocol::Civ { address: 0x74 },
        modes: ICOM_PSK,
        second_dial: false,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ic7760,
        id: "ic-7760",
        protocol: Protocol::Civ { address: 0xb2 },
        modes: ICOM_PSK,
        second_dial: false,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ic7800,
        id: "ic-7800",
        protocol: Protocol::Civ { address: 0x6a },
        modes: ICOM_PSK,
        second_dial: false,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ic7850,
        id: "ic-7850",
        protocol: Protocol::Civ { address: 0x8e },
        modes: ICOM_PSK,
        second_dial: false,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ic9100,
        id: "ic-9100",
        protocol: Protocol::Civ { address: 0x7c },
        modes: ICOM_DV,
        second_dial: false,
        max_hz: 1_320_000_000,
    },
    Profile {
        model: Model::Ic9700,
        id: "ic-9700",
        protocol: Protocol::Civ { address: 0xa2 },
        modes: ICOM_DD,
        second_dial: false,
        max_hz: 1_300_000_000,
    },
    Profile {
        model: Model::Ts480,
        id: "ts-480",
        protocol: text(Some(11), ModeCommand::Md),
        modes: KENWOOD,
        second_dial: true,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ts590S,
        id: "ts-590s",
        protocol: text(Some(11), ModeCommand::Md),
        modes: KENWOOD,
        second_dial: true,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ts590Sg,
        id: "ts-590sg",
        protocol: text(Some(11), ModeCommand::Md),
        modes: KENWOOD,
        second_dial: true,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ts890S,
        id: "ts-890s",
        protocol: text(Some(11), ModeCommand::Sf0),
        modes: TS890,
        second_dial: true,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ts990S,
        id: "ts-990s",
        protocol: text(Some(11), ModeCommand::Om0),
        modes: TS990,
        second_dial: true,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ts2000,
        id: "ts-2000",
        protocol: text(Some(11), ModeCommand::Md),
        modes: KENWOOD,
        second_dial: true,
        max_hz: 1_300_000_000,
    },
    Profile {
        model: Model::FtDx10,
        id: "ftdx10",
        protocol: text(None, ModeCommand::Md0),
        modes: YAESU_PSK,
        second_dial: true,
        max_hz: 75_000_000,
    },
    Profile {
        model: Model::FtDx101,
        id: "ftdx101",
        protocol: text(Some(9), ModeCommand::Md0),
        modes: YAESU_PSK,
        second_dial: true,
        max_hz: 75_000_000,
    },
    Profile {
        model: Model::Ft710,
        id: "ft-710",
        protocol: text(None, ModeCommand::Md0),
        modes: YAESU_PSK,
        second_dial: true,
        max_hz: 75_000_000,
    },
    Profile {
        model: Model::Ft891,
        id: "ft-891",
        protocol: text(None, ModeCommand::Md0),
        modes: YAESU,
        second_dial: true,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ft991A,
        id: "ft-991a",
        protocol: text(Some(9), ModeCommand::Md0),
        modes: FT991A,
        second_dial: true,
        max_hz: 470_000_000,
    },
    Profile {
        model: Model::Ftx1,
        id: "ftx-1",
        protocol: text(Some(9), ModeCommand::Md0),
        modes: FTX1,
        second_dial: true,
        max_hz: 470_000_000,
    },
    Profile {
        model: Model::Ft450,
        id: "ft-450",
        protocol: text(None, ModeCommand::Md0),
        modes: YAESU,
        second_dial: false,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ft950,
        id: "ft-950",
        protocol: text(None, ModeCommand::Md0),
        modes: YAESU,
        second_dial: true,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ft2000,
        id: "ft-2000",
        protocol: text(None, ModeCommand::Md0),
        modes: YAESU,
        second_dial: true,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::FtDx1200,
        id: "ftdx1200",
        protocol: text(None, ModeCommand::Md0),
        modes: YAESU,
        second_dial: true,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::FtDx3000,
        id: "ftdx3000",
        protocol: text(None, ModeCommand::Md0),
        modes: YAESU,
        second_dial: true,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::FtDx5000,
        id: "ftdx5000",
        protocol: text(None, ModeCommand::Md0),
        modes: YAESU,
        second_dial: true,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::K2,
        id: "k2",
        protocol: text(Some(11), ModeCommand::Md),
        modes: K2,
        second_dial: true,
        max_hz: 30_000_000,
    },
    Profile {
        model: Model::K3,
        id: "k3",
        protocol: text(Some(11), ModeCommand::Md),
        modes: ELECRAFT,
        second_dial: true,
        max_hz: 54_000_000,
    },
    Profile {
        model: Model::K3S,
        id: "k3s",
        protocol: text(Some(11), ModeCommand::Md),
        modes: ELECRAFT,
        second_dial: true,
        max_hz: 54_000_000,
    },
    Profile {
        model: Model::K4,
        id: "k4",
        protocol: text(Some(11), ModeCommand::Md),
        modes: ELECRAFT,
        second_dial: true,
        max_hz: 54_000_000,
    },
    Profile {
        model: Model::Kx2,
        id: "kx2",
        protocol: text(Some(11), ModeCommand::Md),
        modes: ELECRAFT,
        second_dial: true,
        max_hz: 54_000_000,
    },
    Profile {
        model: Model::Kx3,
        id: "kx3",
        protocol: text(Some(11), ModeCommand::Md),
        modes: ELECRAFT,
        second_dial: true,
        max_hz: 54_000_000,
    },
    Profile {
        model: Model::X108G,
        id: "x108g",
        protocol: Protocol::Civ { address: 0x70 },
        modes: ICOM,
        second_dial: false,
        max_hz: 54_000_000,
    },
    Profile {
        model: Model::X5105,
        id: "x5105",
        protocol: Protocol::Civ { address: 0x70 },
        modes: ICOM,
        second_dial: false,
        max_hz: 54_000_000,
    },
    Profile {
        model: Model::X6100,
        id: "x6100",
        protocol: Protocol::Civ { address: 0xa4 },
        modes: ICOM,
        second_dial: false,
        max_hz: 54_000_000,
    },
    Profile {
        model: Model::X6200,
        id: "x6200",
        protocol: Protocol::Civ { address: 0xa4 },
        modes: ICOM,
        second_dial: false,
        max_hz: 54_000_000,
    },
    Profile {
        model: Model::G90,
        id: "g90",
        protocol: Protocol::Civ { address: 0x88 },
        modes: ICOM,
        second_dial: false,
        max_hz: 54_000_000,
    },
    Profile {
        model: Model::Ts570,
        id: "ts-570",
        protocol: text(Some(11), ModeCommand::Md),
        modes: KENWOOD,
        second_dial: true,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Ts870s,
        id: "ts-870s",
        protocol: text(Some(11), ModeCommand::Md),
        modes: KENWOOD,
        second_dial: true,
        max_hz: 30_000_000,
    },
    Profile {
        model: Model::Tx500,
        id: "tx-500",
        protocol: text(Some(11), ModeCommand::Md),
        modes: KENWOOD,
        second_dial: true,
        max_hz: 60_000_000,
    },
    Profile {
        model: Model::Qmx,
        id: "qmx",
        protocol: text(Some(11), ModeCommand::Md),
        modes: QMX,
        second_dial: true,
        max_hz: 54_000_000,
    },
    Profile {
        model: Model::Flex6000,
        id: "flex-6000",
        protocol: text(Some(11), ModeCommand::Md),
        modes: FLEX,
        second_dial: true,
        max_hz: 77_000_000,
    },
];
