// SPDX-License-Identifier: GPL-2.0-or-later

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! One-to-many broadcast file transfer.
//!
//! The sender emits fountain-coded packets. A receiver rebuilds the file
//! from any large enough subset and never asks for a missing packet, so
//! any number of stations can receive one transmission, each with its
//! own losses, and a station that tunes in late still gets the file.
//!
//! - [`meta`]: the metadata record (file name, sending station, type
//!   hint, compression, optional ed25519 signature) and the file ID. A
//!   signature proves who sent the file; it is not encryption, and
//!   nothing is ever encrypted.
//! - [`packet`]: data and metadata packets, one per FEC codeword.
//! - [`fountain`]: a systematic random linear fountain code over
//!   GF(256), arithmetic in [`gf256`].
//! - [`transfer`]: turning a file into packets, and packets from any
//!   number of files back into files, with checkpoints so a receiver
//!   can restart without losing what it has heard.
//!
//! The crate is `no_std` and needs only `alloc`. Everything in it is
//! single-threaded and deterministic: the same packets give the same
//! result in any run. Decoding several blocks or files side by side is
//! left to the caller; each [`fountain::BlockDecoder`] is independent.

extern crate alloc;

pub mod fountain;
pub mod gf256;
pub mod meta;
pub mod packet;
pub mod transfer;

pub use meta::{
    build, BuildOptions, DataError, Prepared, ReceivedFile, SignatureStatus, SigningKey,
};
pub use packet::{Packet, PacketError, DATA_OVERHEAD, META_OVERHEAD};
pub use transfer::{
    Checkpoint, CheckpointError, Completed, Receiver, SendError, Sender, META_INTERVAL,
};

#[cfg(test)]
mod vectors {
    //! Test vectors from `docs/on-air-format.md`: a 132-byte text file
    //! sent in 96-byte packets.

    use crate::{build, BuildOptions, Receiver, Sender};

    fn hex(lines: &[&str]) -> Vec<u8> {
        lines
            .iter()
            .flat_map(|l| l.split_whitespace())
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    }

    fn zeros_then(n: usize, tail: &str) -> Vec<u8> {
        let mut out = vec![0u8; n];
        out.extend(hex(&[tail]));
        out
    }

    #[test]
    fn matches_the_documented_vectors() {
        let content = b"N0CALL test bulletin, grid FN31.\n".repeat(4);
        let options = BuildOptions {
            type_hint: "text/plain",
            ..BuildOptions::default()
        };
        let file = build(&content, "hello.txt", "N0CALL", options).unwrap();
        assert_eq!(file.file_id, 0x9E5A_D524);
        let mut meta = hex(&[
            "02 9E 5A D5 24 00 01 00 00 00 00 84 8D 27 D8 97",
            "06 4E 30 43 41 4C 4C 09 68 65 6C 6C 6F 2E 74 78",
            "74 0A 74 65 78 74 2F 70 6C 61 69 6E",
        ]);
        meta.extend(zeros_then(50, "E0 7E"));
        let data0 = hex(&[
            "01 9E 5A D5 24 00 00 00 00 00 02 00 4D 00 00 00",
            "84 4E 30 43 41 4C 4C 20 74 65 73 74 20 62 75 6C",
            "6C 65 74 69 6E 2C 20 67 72 69 64 20 46 4E 33 31",
            "2E 0A 4E 30 43 41 4C 4C 20 74 65 73 74 20 62 75",
            "6C 6C 65 74 69 6E 2C 20 67 72 69 64 20 46 4E 33",
            "31 2E 0A 4E 30 43 41 4C 4C 20 74 65 73 74 38 1B",
        ]);
        let data4 = hex(&[
            "01 9E 5A D5 24 00 00 00 04 00 02 00 4D 00 00 00",
            "84 DF 1A 32 1C CF 13 71 97 50 43 6F 82 75 64 4E",
            "2F C8 3A C4 8B 5A 2D B9 76 FB 84 E0 ED DF F2 56",
            "15 4A DF 1A 32 1C CF 13 71 97 50 43 6F 82 75 64",
            "4E 2F C8 3A C4 8B 5A 2D FE 6D 25 F6 0B 06 CD 88",
            "73 D0 30 CD 80 1E E5 36 36 0B 7D 05 9E 7D 2F B1",
        ]);
        let mut sender = Sender::new(&file, 96).unwrap();
        assert_eq!(sender.meta_packets(), 1);
        let mut out = Vec::new();
        sender.meta_packet(0, &mut out);
        assert_eq!(out, meta);
        for (n, want) in [(0, &data0), (4, &data4)] {
            out.clear();
            sender.data_packet(n, &mut out);
            assert_eq!(&out, want, "data packet {n}");
        }
        // A receiver gets the file from the repair packet, the metadata
        // and the first source packet, in any order.
        let mut receiver = Receiver::new();
        assert_eq!(receiver.push(&data4), Ok(None));
        assert_eq!(receiver.push(&meta), Ok(None));
        let done = receiver.push(&data0).unwrap().expect("finished");
        let got = done.result.unwrap();
        assert_eq!(got.contents, content);
        assert_eq!(got.name, "hello.txt");
        assert_eq!(got.type_hint, "text/plain");
    }
}
