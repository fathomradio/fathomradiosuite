// SPDX-License-Identifier: GPL-2.0-or-later

//! The transfer data: what the fountain code carries.
//!
//! A file travels as one block of transfer data, laid out as follows,
//! with integers little-endian:
//!
//! | Bytes | Field |
//! |---|---|
//! | 1 | Format version, [`DATA_VERSION`] |
//! | 1 | Feature bits, the same as the packet header's |
//! | 8 | Size of the file, in bytes |
//! | 4 | CRC-32 of the file |
//! | 1 + n | File name, UTF-8, length first |
//! | 1 + n | Sending station's callsign, ASCII, length first |
//! | 4 + n | Content, length first: the file, zstd-compressed when the compressed bit is set |
//! | 32 | ed25519 public key, when the signed bit is set |
//! | 64 | ed25519 signature, when the signed bit is set |
//!
//! Everything is plain text or a standard compressed format; nothing is
//! obscured. The signature covers every byte before it, after a fixed
//! domain string, and lets a receiver check who sent the file and that
//! it arrived intact. It does not hide the content.
//!
//! Compression is skipped when it would not make the content smaller.

use alloc::string::String;
use alloc::vec::Vec;

use ed25519_dalek::{Signature, Signer, VerifyingKey};
use ruzstd::decoding::FrameDecoder;
use ruzstd::encoding::{compress_to_vec, CompressionLevel};

use crate::header::HeaderFlags;

/// Transfer data format version this crate writes and reads.
pub const DATA_VERSION: u8 = 1;

/// Longest file name, in bytes.
pub const MAX_NAME_LEN: usize = 255;

/// Longest station callsign, in bytes.
pub const MAX_STATION_LEN: usize = 32;

/// Largest file, in bytes, before compression. A receiver allocates
/// no more than this for a file, whatever the transfer claims.
pub const MAX_FILE_SIZE: u64 = 64 << 20;

/// Size of an ed25519 public key, in bytes.
pub const PUBLIC_KEY_LEN: usize = 32;

/// Size of an ed25519 signature, in bytes.
pub const SIGNATURE_LEN: usize = 64;

/// Signed bytes start with this string, so a signature made for a
/// broadcast cannot be passed off as one made for anything else.
const SIGNATURE_DOMAIN: &[u8] = b"thalweg broadcast data v1\0";

/// A secret key for signing broadcasts.
#[derive(Clone)]
pub struct SigningKey(ed25519_dalek::SigningKey);

impl SigningKey {
    /// The key with secret `seed`.
    #[must_use]
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self(ed25519_dalek::SigningKey::from_bytes(seed))
    }

    /// The public key that checks this key's signatures.
    #[must_use]
    pub fn public_key(&self) -> [u8; PUBLIC_KEY_LEN] {
        self.0.verifying_key().to_bytes()
    }
}

impl core::fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SigningKey")
            .field("public_key", &self.public_key())
            .finish_non_exhaustive()
    }
}

/// Why transfer data could not be built or read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataError {
    /// The file name is empty, too long, or holds a control character
    /// or a path separator.
    BadName,
    /// The station callsign is empty, too long, or not printable ASCII.
    BadStation,
    /// The file is larger than [`MAX_FILE_SIZE`].
    FileTooLarge,
    /// The data ended before a field did.
    Truncated,
    /// Bytes follow the last field.
    TrailingBytes,
    /// The format version is not [`DATA_VERSION`].
    BadVersion,
    /// The feature bits differ from the packet header's, or are unknown.
    FlagMismatch,
    /// The compressed content could not be decompressed to the stated
    /// size.
    Decompress,
    /// The file does not match its CRC-32.
    BadChecksum,
}

impl core::fmt::Display for DataError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::BadName => "bad file name",
            Self::BadStation => "bad station callsign",
            Self::FileTooLarge => "file too large",
            Self::Truncated => "transfer data truncated",
            Self::TrailingBytes => "extra bytes after the transfer data",
            Self::BadVersion => "unknown transfer data version",
            Self::FlagMismatch => "transfer data flags do not match the packets",
            Self::Decompress => "content does not decompress",
            Self::BadChecksum => "file checksum mismatch",
        })
    }
}

/// Whether a received file was signed, and whether the signature holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignatureStatus {
    /// No signature was sent.
    Unsigned,
    /// The signature is valid for this public key.
    Valid([u8; PUBLIC_KEY_LEN]),
    /// The signature does not match the data, or the key is malformed.
    Invalid([u8; PUBLIC_KEY_LEN]),
}

/// A file taken out of transfer data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceivedFile {
    /// File name as sent. Check it before using it as a path.
    pub name: String,
    /// Callsign of the sending station.
    pub station: String,
    /// The file.
    pub contents: Vec<u8>,
    /// Whether the content was sent compressed.
    pub compressed: bool,
    /// The signature check.
    pub signature: SignatureStatus,
}

/// Options for [`build`].
#[derive(Clone, Copy, Debug, Default)]
pub struct BuildOptions<'a> {
    /// Compress the file when that makes it smaller.
    pub compress: bool,
    /// Sign the data with this key.
    pub signing_key: Option<&'a SigningKey>,
}

fn check_name(name: &str) -> Result<(), DataError> {
    let bad = |c: char| c.is_control() || c == '/' || c == '\\';
    if name.is_empty()
        || name == "."
        || name == ".."
        || name.len() > MAX_NAME_LEN
        || name.chars().any(bad)
    {
        Err(DataError::BadName)
    } else {
        Ok(())
    }
}

fn check_station(station: &str) -> Result<(), DataError> {
    if station.is_empty()
        || station.len() > MAX_STATION_LEN
        || !station.bytes().all(|b| b.is_ascii_graphic())
    {
        Err(DataError::BadStation)
    } else {
        Ok(())
    }
}

/// Build the transfer data for `contents`, sent as `name` by `station`.
/// Returns the data and the feature bits for its packet headers.
///
/// # Errors
///
/// If the name or station is not valid, or the file is too large.
pub fn build(
    contents: &[u8],
    name: &str,
    station: &str,
    options: BuildOptions<'_>,
) -> Result<(Vec<u8>, HeaderFlags), DataError> {
    check_name(name)?;
    check_station(station)?;
    if contents.len() as u64 > MAX_FILE_SIZE {
        return Err(DataError::FileTooLarge);
    }
    let compressed = options
        .compress
        .then(|| compress_to_vec(contents, CompressionLevel::Fastest))
        .filter(|packed| packed.len() < contents.len());
    let mut bits = 0;
    if compressed.is_some() {
        bits |= HeaderFlags::COMPRESSED;
    }
    if options.signing_key.is_some() {
        bits |= HeaderFlags::SIGNED;
    }
    let content = compressed.as_deref().unwrap_or(contents);

    let mut data = Vec::with_capacity(
        content.len() + name.len() + station.len() + 20 + PUBLIC_KEY_LEN + SIGNATURE_LEN,
    );
    data.push(DATA_VERSION);
    data.push(bits);
    data.extend_from_slice(&(contents.len() as u64).to_le_bytes());
    data.extend_from_slice(&crc32(contents).to_le_bytes());
    data.push(name.len() as u8);
    data.extend_from_slice(name.as_bytes());
    data.push(station.len() as u8);
    data.extend_from_slice(station.as_bytes());
    data.extend_from_slice(&(content.len() as u32).to_le_bytes());
    data.extend_from_slice(content);
    if let Some(key) = options.signing_key {
        data.extend_from_slice(&key.public_key());
        let signature = key.0.sign(&signed_message(&data));
        data.extend_from_slice(&signature.to_bytes());
    }
    let flags = HeaderFlags::from_bits(bits).expect("known flags");
    Ok((data, flags))
}

fn signed_message(data: &[u8]) -> Vec<u8> {
    let mut message = Vec::with_capacity(SIGNATURE_DOMAIN.len() + data.len());
    message.extend_from_slice(SIGNATURE_DOMAIN);
    message.extend_from_slice(data);
    message
}

/// Reads fields from the front of a byte slice.
struct Fields<'a> {
    rest: &'a [u8],
}

impl<'a> Fields<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], DataError> {
        if self.rest.len() < n {
            return Err(DataError::Truncated);
        }
        let (head, tail) = self.rest.split_at(n);
        self.rest = tail;
        Ok(head)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], DataError> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    fn short_text(&mut self) -> Result<&'a [u8], DataError> {
        let [len] = self.array()?;
        self.take(usize::from(len))
    }
}

/// Read the file out of transfer data whose packets carried `flags`.
///
/// A bad signature does not stop the file from being returned; the
/// result says so in [`ReceivedFile::signature`].
///
/// # Errors
///
/// If the data is malformed, does not decompress, or does not match
/// its checksum.
pub fn parse(data: &[u8], flags: HeaderFlags) -> Result<ReceivedFile, DataError> {
    let mut fields = Fields { rest: data };
    let [version, bits] = fields.array()?;
    if version != DATA_VERSION {
        return Err(DataError::BadVersion);
    }
    if bits != flags.bits() {
        return Err(DataError::FlagMismatch);
    }
    let file_size = u64::from_le_bytes(fields.array()?);
    let crc = u32::from_le_bytes(fields.array()?);
    let name = core::str::from_utf8(fields.short_text()?).map_err(|_| DataError::BadName)?;
    check_name(name)?;
    let station = core::str::from_utf8(fields.short_text()?).map_err(|_| DataError::BadStation)?;
    check_station(station)?;
    let content_len = u32::from_le_bytes(fields.array()?) as usize;
    let content = fields.take(content_len)?;
    let signed_len = data.len() - fields.rest.len();
    let signature = if bits & HeaderFlags::SIGNED != 0 {
        let key: [u8; PUBLIC_KEY_LEN] = fields.array()?;
        let signed_len = signed_len + PUBLIC_KEY_LEN;
        let signature: [u8; SIGNATURE_LEN] = fields.array()?;
        let message = signed_message(&data[..signed_len]);
        let valid = VerifyingKey::from_bytes(&key).is_ok_and(|verifier| {
            verifier
                .verify_strict(&message, &Signature::from_bytes(&signature))
                .is_ok()
        });
        if valid {
            SignatureStatus::Valid(key)
        } else {
            SignatureStatus::Invalid(key)
        }
    } else {
        SignatureStatus::Unsigned
    };
    if !fields.rest.is_empty() {
        return Err(DataError::TrailingBytes);
    }
    if file_size > MAX_FILE_SIZE {
        return Err(DataError::FileTooLarge);
    }
    let compressed = bits & HeaderFlags::COMPRESSED != 0;
    let contents = if compressed {
        let mut out = Vec::with_capacity(file_size as usize);
        FrameDecoder::new()
            .decode_all_to_vec(content, &mut out)
            .map_err(|_| DataError::Decompress)?;
        if out.len() as u64 != file_size {
            return Err(DataError::Decompress);
        }
        out
    } else {
        if content.len() as u64 != file_size {
            return Err(DataError::Truncated);
        }
        content.to_vec()
    };
    if crc32(&contents) != crc {
        return Err(DataError::BadChecksum);
    }
    Ok(ReceivedFile {
        name: name.into(),
        station: station.into(),
        contents,
        compressed,
        signature,
    })
}

/// CRC-32 lookup table for the reflected polynomial 0xEDB88320.
const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// CRC-32 as used by zip and Ethernet: reflected polynomial 0xEDB88320,
/// initial value and final xor 0xFFFFFFFF.
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc = CRC_TABLE[((crc ^ u32::from(byte)) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::{
        build, crc32, parse, BuildOptions, DataError, SignatureStatus, SigningKey, MAX_NAME_LEN,
    };
    use crate::header::HeaderFlags;

    fn text() -> Vec<u8> {
        let line = b"N0CALL broadcast test, grid FN31. The quick brown fox jumps.\n";
        line.iter().copied().cycle().take(4000).collect()
    }

    fn key() -> SigningKey {
        SigningKey::from_seed(&[7; 32])
    }

    #[test]
    fn crc32_check_value() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn plain_round_trip() {
        let file = b"short file".to_vec();
        let (data, flags) = build(&file, "a.txt", "N0CALL", BuildOptions::default()).unwrap();
        assert_eq!(flags.bits(), 0);
        let got = parse(&data, flags).unwrap();
        assert_eq!(got.contents, file);
        assert_eq!(got.name, "a.txt");
        assert_eq!(got.station, "N0CALL");
        assert!(!got.compressed);
        assert_eq!(got.signature, SignatureStatus::Unsigned);
    }

    #[test]
    fn compressed_and_signed_round_trip() {
        let file = text();
        let key = key();
        let options = BuildOptions {
            compress: true,
            signing_key: Some(&key),
        };
        let (data, flags) = build(&file, "bulletin.txt", "K1AMXT", options).unwrap();
        assert_eq!(flags.bits(), HeaderFlags::COMPRESSED | HeaderFlags::SIGNED);
        assert!(data.len() < file.len() / 4, "{} bytes", data.len());
        let got = parse(&data, flags).unwrap();
        assert_eq!(got.contents, file);
        assert!(got.compressed);
        assert_eq!(got.signature, SignatureStatus::Valid(key.public_key()));
    }

    #[test]
    fn incompressible_files_are_sent_as_they_are() {
        let mut state = 12_345u32;
        let file: Vec<u8> = (0..300)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect();
        let options = BuildOptions {
            compress: true,
            signing_key: None,
        };
        let (data, flags) = build(&file, "x.bin", "N0CALL", options).unwrap();
        assert_eq!(flags.bits(), 0);
        assert_eq!(parse(&data, flags).unwrap().contents, file);
    }

    #[test]
    fn a_tampered_file_fails_its_signature() {
        let file = b"plain text, signed".to_vec();
        let key = key();
        let options = BuildOptions {
            compress: false,
            signing_key: Some(&key),
        };
        let (mut data, flags) = build(&file, "a.txt", "N0CALL", options).unwrap();
        // Change the station callsign but keep every length.
        let at = data.windows(6).position(|w| w == b"N0CALL").unwrap();
        data[at..at + 6].copy_from_slice(b"K1AMXT");
        let got = parse(&data, flags).unwrap();
        assert_eq!(got.signature, SignatureStatus::Invalid(key.public_key()));

        // A damaged file fails its checksum whether signed or not.
        let (mut data, flags) = build(&file, "a.txt", "N0CALL", options).unwrap();
        let at = data.windows(6).position(|w| w == b"signed").unwrap();
        data[at] ^= 1;
        assert_eq!(parse(&data, flags), Err(DataError::BadChecksum));
    }

    #[test]
    fn rejects_malformed_data() {
        let file = b"abc".to_vec();
        let (data, flags) = build(&file, "a.txt", "N0CALL", BuildOptions::default()).unwrap();
        for len in 0..data.len() {
            assert!(parse(&data[..len], flags).is_err(), "{len}");
        }
        let mut longer = data.clone();
        longer.push(0);
        assert_eq!(parse(&longer, flags), Err(DataError::TrailingBytes));
        let mut version = data.clone();
        version[0] = 2;
        assert_eq!(parse(&version, flags), Err(DataError::BadVersion));
        let signed = HeaderFlags::from_bits(HeaderFlags::SIGNED).unwrap();
        assert_eq!(parse(&data, signed), Err(DataError::FlagMismatch));
    }

    #[test]
    fn rejects_bad_names_and_stations() {
        let opts = BuildOptions::default();
        let long = "n".repeat(MAX_NAME_LEN + 1);
        for name in ["", ".", "..", "../x", "a/b", "a\\b", "a\nb", long.as_str()] {
            assert_eq!(
                build(b"x", name, "N0CALL", opts),
                Err(DataError::BadName),
                "{name:?}"
            );
        }
        for station in ["", "N0 CALL", "N0CALLÉ"] {
            assert_eq!(
                build(b"x", "a", station, opts),
                Err(DataError::BadStation),
                "{station:?}"
            );
        }
    }
}
