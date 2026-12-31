//! What the frames of JS8 say, and the frames for a text.
//!
//! JS8 sends 72 bits and three flags in each period. This crate turns them into
//! callsigns, commands and text and back. The signal is in
//! `fathomdigital-modes`.
//!
//! Taken from the js8 crate by Pieter Ibelings, under the MIT License, with
//! small changes. The rules for messages and the dictionary are from
//! github.com/js8call/jsc, which their owner placed under the MIT License. See
//! `LICENSE-js8` and `LICENSE-jsc`.

#![forbid(unsafe_code)]

mod assemble;
mod checksum;
mod compose;
mod data;
mod fields;
mod frame;
mod frames;

pub use assemble::{Assembler, Message};
pub use compose::frames_for;
pub use frame::{Frame, DATA, FIRST, LAST};
pub use frames::{read, Kind, Said};
