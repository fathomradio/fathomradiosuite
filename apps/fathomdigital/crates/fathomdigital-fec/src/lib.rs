//! Forward error correction written from published definitions.
//!
//! [`crc16_iso_hdlc`] is the HDLC / AX.25 frame check. [`conv_encode`] and
//! [`conv_decode`] are the standard rate-1/2 constraint-length-7 code with
//! the published generators 171 and 133 (octal) and a hard-decision Viterbi
//! decoder. Soft metrics belong with the mode that needs them.

#![forbid(unsafe_code)]

mod crc;
mod viterbi;

pub use crc::crc16_iso_hdlc;
pub use viterbi::{conv_decode, conv_encode, FecError};
