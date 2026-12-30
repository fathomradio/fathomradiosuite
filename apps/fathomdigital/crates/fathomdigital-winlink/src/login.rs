//! The answer to a gateway's challenge, so that the password itself is never
//! sent.
//!
//! The specification names the two lines and not how the answer is made. This
//! is translated from paclink-unix (`wl2k.c`), a client for Winlink. Its
//! notice:
//!
//! Copyright 2006 Nicholas S. Castellano <n2qz@arrl.net> and others.
//!
//! This program is free software; you can redistribute it and/or modify it
//! under the terms of the GNU General Public License as published by the Free
//! Software Foundation; either version 2 of the License, or (at your option)
//! any later version.

use md5::{Digest, Md5};

/// Every client adds the same bytes.
const SALT: [u8; 64] = [
    77, 197, 101, 206, 190, 249, 93, 200, 51, 243, 93, 237, 71, 94, 239, 138, 68, 108, 70, 185,
    225, 137, 217, 16, 51, 122, 193, 48, 194, 195, 198, 175, 172, 169, 70, 84, 61, 62, 104, 186,
    114, 52, 61, 168, 66, 129, 192, 208, 187, 249, 232, 193, 41, 113, 41, 45, 240, 16, 29, 228,
    208, 228, 61, 20,
];

/// Eight digits for the line `;PR:`.
#[must_use]
pub fn answer(challenge: &str, password: &str) -> String {
    let sum = Md5::new()
        .chain_update(challenge)
        .chain_update(password)
        .chain_update(SALT)
        .finalize();
    let number = u32::from_le_bytes([sum[0], sum[1], sum[2], sum[3] & 0x3f]);
    format!("{:08}", number % 100_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two examples in the tests of wl2k-go (MIT License).
    #[test]
    fn it_agrees_with_another_program() {
        assert_eq!(answer("23753528", "FOOBAR"), "72768415");
        assert_eq!(answer("23753528", "FooBar"), "95074758");
    }
}
