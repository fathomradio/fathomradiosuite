//! Operator-facing mode catalog, plus the in-tree channel probe.
//!
//! Every amateur mode in [`catalog`] is metadata. [`open_decoder`] and
//! [`open_encoder`] open the modes whose codec is in this tree, which is
//! [`ft`], [`wspr`], [`jt`], [`psk`], [`rtty`], [`sitor`], [`pocsag`], [`ale`],
//! [`funcube`], [`ax100`], [`hades`] and [`packet::audio`], and otherwise say why there is none. [`probe`] is an
//! aligned tone used to exercise the traits; it is not transmitted on the air.
//!
//! [`ax25_fcs`] delegates to the ISO-HDLC CRC. It is the one link-layer helper
//! that is fully specified and small enough to ship with the scaffold.
//!
//! [`packet`] is the receive side of AX.25 and APRS over a KISS TNC.

#![forbid(unsafe_code)]

pub mod ale;
pub mod ax100;
mod catalog;
mod framed;
pub mod freedv;
pub mod ft;
pub mod funcube;
pub mod hades;
pub mod hell;
mod ita2;
pub mod jt;
pub mod navtex;
pub mod packet;
pub mod pocsag;
mod probe;
pub mod psk;
pub mod psk_find;
mod reed;
pub mod rsid;
pub mod rtty;
pub mod rtty_find;
pub mod sitor;
pub mod ssdv;
pub mod sstv;
pub mod tones;
mod varicode;
mod weak;
pub mod wefax;
pub mod wspr;
pub mod wwv;

pub use catalog::{
    catalog, ft_mode, jt_mode, open_decoder, open_encoder, packet_speed, psk_config, rtty_speed,
    tones_config,
};
pub use probe::{probe_decoder, probe_encoder, probe_info, ProbeDecoder, ProbeEncoder};

use fathomdigital_core::{ModeInfo, ModeRegistry};
use fathomdigital_fec::crc16_iso_hdlc;

/// Registry filled from [`catalog`].
#[must_use]
pub fn builtin_registry() -> ModeRegistry {
    let mut registry = ModeRegistry::new();
    for info in catalog() {
        registry
            .register(*info)
            .expect("catalog ids are unique and valid");
    }
    registry
}

/// AX.25 frame check sequence for `frame_without_fcs`.
///
/// The two FCS bytes on the wire are this value, little-endian.
#[must_use]
pub fn ax25_fcs(frame_without_fcs: &[u8]) -> u16 {
    crc16_iso_hdlc(frame_without_fcs)
}

/// Look up one catalog entry.
#[must_use]
pub fn mode(id: &str) -> Option<ModeInfo> {
    catalog().iter().copied().find(|info| info.id == id)
}

#[cfg(test)]
mod tests {
    use fathomdigital_core::{ModeFamily, ModeStatus};

    use super::*;

    #[test]
    fn catalog_covers_every_family_the_suite_owns() {
        let required = [
            "ft8",
            "ft4",
            "wspr",
            "jt65-a",
            "jt9-a",
            "fst4",
            "fst4w",
            "q65",
            "msk144",
            "jt4-g",
            "echo",
            "js8-slow",
            "js8-normal",
            "js8-fast",
            "js8-turbo",
            "psk31",
            "psk63",
            "psk125",
            "qpsk31",
            "8psk500",
            "rtty-45",
            "rtty-50",
            "rtty-75",
            "olivia-8-250",
            "olivia-32-1000",
            "contestia-8-250",
            "contestia-32-1000",
            "mfsk16",
            "mfsk8",
            "dominoex-4",
            "dominoex-22",
            "thor-4",
            "thor-22",
            "mt63-500-short",
            "mt63-2000-long",
            "hell",
            "hell-smt",
            "hell-cmt",
            "ifkp",
            "fsq",
            "sstv-martin",
            "sstv-scottie",
            "sstv-robot",
            "sstv-pd",
            "sstv-wraase",
            "sstv-pasokon",
            "sstv-fax480",
            "sstv-mmsstv",
            "wwv",
            "hamdrm",
            "winlink-b2f",
            "ax25",
            "packet-300",
            "packet-1200",
            "packet-9600",
            "ardop",
            "vara-bridge",
            "pactor-bridge",
            "clover-bridge",
            "gtor-bridge",
            "navtex",
            "sitor-b",
            "ale-2g",
            "ax100",
            "hades",
            "wefax",
            "pocsag",
            "freedv",
        ];
        for id in required {
            assert!(mode(id).is_some(), "missing {id}");
        }
        assert!(mode("cw").is_none(), "CW stays in FathomCW");
        let families: Vec<ModeFamily> = catalog().iter().map(|info| info.family).collect();
        for family in [
            ModeFamily::WeakSignal,
            ModeFamily::Keyboard,
            ModeFamily::Image,
            ModeFamily::Winlink,
            ModeFamily::Utility,
            ModeFamily::Voice,
        ] {
            assert!(families.contains(&family), "missing family {family:?}");
        }
    }

    #[test]
    fn catalog_ids_are_unique_and_in_tree_modes_open() {
        let registry = builtin_registry();
        assert_eq!(registry.list().len(), catalog().len());
        for info in catalog() {
            let in_tree = info.status == ModeStatus::InTree;
            let in_tree = in_tree && catalog::has_text(info);
            assert_eq!(open_decoder(info.id).is_ok(), in_tree, "{}", info.id);
            assert_eq!(open_encoder(info.id).is_ok(), in_tree, "{}", info.id);
        }
        assert_eq!(mode("rtty-45").unwrap().status, ModeStatus::InTree);
        assert!(mode("probe").is_none());
        assert_eq!(mode("ardop").unwrap().status, ModeStatus::FathomModem);
        assert_eq!(mode("vara-bridge").unwrap().status, ModeStatus::ExternalTnc);
        assert!(open_decoder("q65").is_err());
        assert!(open_decoder("ardop").is_err());
        assert!(open_decoder("vara-bridge").is_err());
        assert!(open_decoder("not-a-mode").is_err());
    }

    #[test]
    fn ax25_fcs_matches_the_crc() {
        assert_eq!(ax25_fcs(b"123456789"), 0x906e);
    }
}
