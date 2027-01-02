//! Digital slow-scan television, or HamDRM: files, mostly pictures, in up to
//! 57 carriers at once.
//!
//! The signal is that of Digital Radio Mondiale, which ETSI ES 201 980
//! describes, in a narrower form of its own. What differs was taken from the
//! transmitter of Dream by Volker Fischer (Technische Universitaet Darmstadt)
//! as Ties Bos, PA0MBO, and Johan Maes, ON4QZ, changed it for amateurs. It is
//! under the GNU General Public License, version 2 or later: the carriers, the
//! pilots, the description of a frame, the code rates and how a file becomes
//! packets. The receiver is written from scratch.

mod code;
mod frame;
mod grid;
mod receive;
mod repair;
mod send;

pub use code::Points;
pub use frame::{File, Form};
pub use grid::Robustness;
pub use receive::{DrmEvent, DrmReceiver, Signal};
pub use send::DrmSend;
