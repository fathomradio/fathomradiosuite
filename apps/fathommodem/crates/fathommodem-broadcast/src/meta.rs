// SPDX-License-Identifier: GPL-2.0-or-later

//! What a broadcast sends about its file, and checking the file that
//! arrives.
//!
//! A broadcast carries two things. The content, the file itself or its
//! zstd compression, is what the fountain code carries in data packets.
//! The metadata record describes it and is repeated in metadata packets,
//! so a station that tunes in late still gets it. The record is laid out
//! as follows, with integers big-endian:
//!
//! | Bytes | Field |
//! |---|---|
//! | 1 | Flags: bit 0 compressed with zstd, bit 1 signed; the others zero |
//! | 4 | Size of the file, in bytes, before any compression |
//! | 4 | CRC-32 of the file |
//! | 1 + n | Sending station's callsign, ASCII, length first |
//! | 1 + n | File name, UTF-8, length first |
//! | 1 + n | Type hint, such as a MIME type, ASCII, length first; may be empty |
//! | 32 | ed25519 public key, when the signed bit is set |
//! | 64 | ed25519 signature, when the signed bit is set |
//!
//! The file ID is the first four bytes, big-endian, of the SHA-256 of
//! the record without its signature followed by the content. Sending
//! the same file the same way again gives the same ID, so a receiver
//! can combine packets from both.
//!
//! Everything is plain text or a standard compressed format; nothing is
//! obscured. The signature covers a fixed domain string, the record
//! without its signature and the content. It lets a receiver check who
//! sent the file and that it arrived intact. It does not hide anything.
//! The public key is the key ID: a receiver checks the signature without
//! a key list, and decides whether it trusts the key by comparing it
//! with keys it knows.
//!
//! Compression is skipped when it would not make the content smaller.

use alloc::string::String;
use alloc::vec::Vec;

use ed25519_dalek::{Signature, Signer, VerifyingKey};
use ruzstd::decoding::FrameDecoder;
use ruzstd::encoding::{compress_to_vec, CompressionLevel};
use sha2::{Digest, Sha256};

/// Longest file name, in bytes.
pub const MAX_NAME_LEN: usize = 255;

/// Longest station callsign, in bytes.
pub const MAX_STATION_LEN: usize = 32;

/// Longest type hint, in bytes.
pub const MAX_TYPE_LEN: usize = 64;

/// Largest file, in bytes, before compression. A receiver allocates
/// no more than this for a file, whatever the transfer claims.
pub const MAX_FILE_SIZE: u64 = 64 << 20;

/// Size of an ed25519 public key, in bytes.
pub const PUBLIC_KEY_LEN: usize = 32;

/// Size of an ed25519 signature, in bytes.
pub const SIGNATURE_LEN: usize = 64;

/// Flag bit: the content is the file compressed with zstd.
pub const FLAG_COMPRESSED: u8 = 1 << 0;

/// Flag bit: the record ends with a public key and a signature.
pub const FLAG_SIGNED: u8 = 1 << 1;

const KNOWN_FLAGS: u8 = FLAG_COMPRESSED | FLAG_SIGNED;

/// Signed bytes start with this string, so a signature made for a
/// broadcast cannot be passed off as one made for anything else.
const SIGNATURE_DOMAIN: &[u8] = b"fathommodem broadcast v1\0";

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

/// Why a broadcast could not be built, or its file not read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataError {
    /// The file name is empty, too long, or holds a control character
    /// or a path separator.
    BadName,
    /// The station callsign is empty, too long, or not printable ASCII.
    BadStation,
    /// The type hint is too long or not printable ASCII.
    BadType,
    /// The file is larger than [`MAX_FILE_SIZE`].
    FileTooLarge,
    /// The record ended before a field did.
    Truncated,
    /// Bytes other than zero padding follow the record.
    TrailingBytes,
    /// A flag bit this version does not define is set.
    BadFlags,
    /// The record and content do not hash to the file ID.
    FileId,
    /// The compressed content could not be decompressed to the stated
    /// size.
    Decompress,
    /// The file does not match its size or CRC-32.
    BadChecksum,
}

impl core::fmt::Display for DataError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::BadName => "bad file name",
            Self::BadStation => "bad station callsign",
            Self::BadType => "bad type hint",
            Self::FileTooLarge => "file too large",
            Self::Truncated => "metadata truncated",
            Self::TrailingBytes => "extra bytes after the metadata",
            Self::BadFlags => "unknown metadata flags",
            Self::FileId => "metadata and content do not match the file ID",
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

/// A file taken out of a broadcast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceivedFile {
    /// File name as sent. Check it before using it as a path.
    pub name: String,
    /// Callsign of the sending station.
    pub station: String,
    /// Type hint as sent, possibly empty.
    pub type_hint: String,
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
    /// Sign with this key.
    pub signing_key: Option<&'a SigningKey>,
    /// Type hint, such as a MIME type. May be empty.
    pub type_hint: &'a str,
}

/// A file ready to broadcast.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prepared {
    /// The file ID.
    pub file_id: u32,
    /// The metadata record.
    pub record: Vec<u8>,
    /// What the fountain code carries.
    pub content: Vec<u8>,
}

impl Prepared {
    /// Whether the content is compressed.
    #[must_use]
    pub fn compressed(&self) -> bool {
        self.record[0] & FLAG_COMPRESSED != 0
    }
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

fn check_type(hint: &str) -> Result<(), DataError> {
    if hint.len() > MAX_TYPE_LEN || !hint.bytes().all(|b| b.is_ascii_graphic()) {
        Err(DataError::BadType)
    } else {
        Ok(())
    }
}

/// The file ID of a record, without its signature, and its content.
#[must_use]
pub fn file_id(unsigned_record: &[u8], content: &[u8]) -> u32 {
    let mut hash = Sha256::new();
    hash.update(unsigned_record);
    hash.update(content);
    let digest = hash.finalize();
    u32::from_be_bytes([digest[0], digest[1], digest[2], digest[3]])
}

fn signed_message(unsigned_record: &[u8], content: &[u8]) -> Vec<u8> {
    let mut message =
        Vec::with_capacity(SIGNATURE_DOMAIN.len() + unsigned_record.len() + content.len());
    message.extend_from_slice(SIGNATURE_DOMAIN);
    message.extend_from_slice(unsigned_record);
    message.extend_from_slice(content);
    message
}

/// Prepare `contents` to be sent as `name` by `station`.
///
/// # Errors
///
/// If the name, station or type hint is not valid, or the file is too
/// large.
pub fn build(
    contents: &[u8],
    name: &str,
    station: &str,
    options: BuildOptions<'_>,
) -> Result<Prepared, DataError> {
    check_name(name)?;
    check_station(station)?;
    check_type(options.type_hint)?;
    if contents.len() as u64 > MAX_FILE_SIZE {
        return Err(DataError::FileTooLarge);
    }
    let compressed = options
        .compress
        .then(|| compress_to_vec(contents, CompressionLevel::Fastest))
        .filter(|packed| packed.len() < contents.len());
    let mut flags = 0;
    if compressed.is_some() {
        flags |= FLAG_COMPRESSED;
    }
    if options.signing_key.is_some() {
        flags |= FLAG_SIGNED;
    }
    let content = compressed.unwrap_or_else(|| contents.to_vec());

    let mut record = Vec::with_capacity(
        12 + name.len() + station.len() + options.type_hint.len() + PUBLIC_KEY_LEN + SIGNATURE_LEN,
    );
    record.push(flags);
    record.extend_from_slice(&(contents.len() as u32).to_be_bytes());
    record.extend_from_slice(&crc32(contents).to_be_bytes());
    for text in [station, name, options.type_hint] {
        record.push(text.len() as u8);
        record.extend_from_slice(text.as_bytes());
    }
    if let Some(key) = options.signing_key {
        record.extend_from_slice(&key.public_key());
    }
    let file_id = file_id(&record, &content);
    if let Some(key) = options.signing_key {
        let signature = key.0.sign(&signed_message(&record, &content));
        record.extend_from_slice(&signature.to_bytes());
    }
    Ok(Prepared {
        file_id,
        record,
        content,
    })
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

/// A metadata record, read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metadata {
    /// Flag bits.
    pub flags: u8,
    /// Size of the file, in bytes.
    pub file_size: u32,
    /// CRC-32 of the file.
    pub crc: u32,
    /// Sending station's callsign.
    pub station: String,
    /// File name.
    pub name: String,
    /// Type hint, possibly empty.
    pub type_hint: String,
    /// Public key and signature, when signed.
    pub signature: Option<([u8; PUBLIC_KEY_LEN], [u8; SIGNATURE_LEN])>,
    /// Length of the record without its signature.
    pub unsigned_len: usize,
}

impl Metadata {
    /// Read a record from the front of `bytes`. Anything after it must
    /// be zero padding.
    ///
    /// # Errors
    ///
    /// If a field is malformed or missing.
    pub fn parse(bytes: &[u8]) -> Result<Self, DataError> {
        let mut fields = Fields { rest: bytes };
        let [flags] = fields.array()?;
        if flags & !KNOWN_FLAGS != 0 {
            return Err(DataError::BadFlags);
        }
        let file_size = u32::from_be_bytes(fields.array()?);
        let crc = u32::from_be_bytes(fields.array()?);
        let station =
            core::str::from_utf8(fields.short_text()?).map_err(|_| DataError::BadStation)?;
        check_station(station)?;
        let name = core::str::from_utf8(fields.short_text()?).map_err(|_| DataError::BadName)?;
        check_name(name)?;
        let type_hint =
            core::str::from_utf8(fields.short_text()?).map_err(|_| DataError::BadType)?;
        check_type(type_hint)?;
        let mut unsigned_len = bytes.len() - fields.rest.len();
        let signature = if flags & FLAG_SIGNED != 0 {
            let key = fields.array()?;
            unsigned_len += PUBLIC_KEY_LEN;
            Some((key, fields.array()?))
        } else {
            None
        };
        if fields.rest.iter().any(|&b| b != 0) {
            return Err(DataError::TrailingBytes);
        }
        if u64::from(file_size) > MAX_FILE_SIZE {
            return Err(DataError::FileTooLarge);
        }
        Ok(Self {
            flags,
            file_size,
            crc,
            station: station.into(),
            name: name.into(),
            type_hint: type_hint.into(),
            signature,
            unsigned_len,
        })
    }
}

/// Check and unpack the file of broadcast `file_id` from its metadata
/// `record`, which may be followed by zero padding, and its `content`.
///
/// A bad signature does not stop the file from being returned; the
/// result says so in [`ReceivedFile::signature`].
///
/// # Errors
///
/// If the record is malformed, the record and content do not match the
/// file ID, or the file does not decompress or match its checksum.
pub fn finish(file_id: u32, record: &[u8], content: &[u8]) -> Result<ReceivedFile, DataError> {
    let meta = Metadata::parse(record)?;
    let unsigned = &record[..meta.unsigned_len];
    if self::file_id(unsigned, content) != file_id {
        return Err(DataError::FileId);
    }
    let signature = match meta.signature {
        None => SignatureStatus::Unsigned,
        Some((key, signature)) => {
            let message = signed_message(unsigned, content);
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
        }
    };
    let compressed = meta.flags & FLAG_COMPRESSED != 0;
    let contents = if compressed {
        let mut out = Vec::with_capacity(meta.file_size as usize);
        FrameDecoder::new()
            .decode_all_to_vec(content, &mut out)
            .map_err(|_| DataError::Decompress)?;
        out
    } else {
        content.to_vec()
    };
    if contents.len() != meta.file_size as usize || crc32(&contents) != meta.crc {
        return Err(DataError::BadChecksum);
    }
    Ok(ReceivedFile {
        name: meta.name,
        station: meta.station,
        type_hint: meta.type_hint,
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
        build, crc32, file_id, finish, BuildOptions, DataError, Metadata, SignatureStatus,
        SigningKey, FLAG_COMPRESSED, FLAG_SIGNED, MAX_NAME_LEN,
    };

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
        let options = BuildOptions {
            type_hint: "text/plain",
            ..BuildOptions::default()
        };
        let p = build(&file, "a.txt", "N0CALL", options).unwrap();
        assert!(!p.compressed());
        assert_eq!(p.content, file);
        let got = finish(p.file_id, &p.record, &p.content).unwrap();
        assert_eq!(got.contents, file);
        assert_eq!(got.name, "a.txt");
        assert_eq!(got.station, "N0CALL");
        assert_eq!(got.type_hint, "text/plain");
        assert!(!got.compressed);
        assert_eq!(got.signature, SignatureStatus::Unsigned);
        // Zero padding after the record is allowed.
        let mut padded = p.record.clone();
        padded.extend_from_slice(&[0; 9]);
        assert_eq!(finish(p.file_id, &padded, &p.content).unwrap(), got);
    }

    #[test]
    fn compressed_and_signed_round_trip() {
        let file = text();
        let key = key();
        let options = BuildOptions {
            compress: true,
            signing_key: Some(&key),
            type_hint: "",
        };
        let p = build(&file, "bulletin.txt", "K1AMXT", options).unwrap();
        assert_eq!(p.record[0], FLAG_COMPRESSED | FLAG_SIGNED);
        assert!(
            p.content.len() < file.len() / 4,
            "{} bytes",
            p.content.len()
        );
        let got = finish(p.file_id, &p.record, &p.content).unwrap();
        assert_eq!(got.contents, file);
        assert!(got.compressed);
        assert_eq!(got.signature, SignatureStatus::Valid(key.public_key()));
        // The same file built again gets the same ID.
        assert_eq!(build(&file, "bulletin.txt", "K1AMXT", options).unwrap(), p);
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
            ..BuildOptions::default()
        };
        let p = build(&file, "x.bin", "N0CALL", options).unwrap();
        assert!(!p.compressed());
        assert_eq!(
            finish(p.file_id, &p.record, &p.content).unwrap().contents,
            file
        );
    }

    #[test]
    fn a_tampered_record_fails_its_signature() {
        let file = b"plain text, signed".to_vec();
        let key = key();
        let options = BuildOptions {
            signing_key: Some(&key),
            ..BuildOptions::default()
        };
        let p = build(&file, "a.txt", "N0CALL", options).unwrap();
        // Change the station callsign but keep every length, and give
        // the record the file ID that goes with the change.
        let mut record = p.record.clone();
        let at = record.windows(6).position(|w| w == b"N0CALL").unwrap();
        record[at..at + 6].copy_from_slice(b"K1AMXT");
        let meta = Metadata::parse(&record).unwrap();
        let id = file_id(&record[..meta.unsigned_len], &p.content);
        let got = finish(id, &record, &p.content).unwrap();
        assert_eq!(got.signature, SignatureStatus::Invalid(key.public_key()));
        // Without the new ID the change is caught before that.
        assert_eq!(
            finish(p.file_id, &record, &p.content),
            Err(DataError::FileId)
        );
    }

    #[test]
    fn damaged_content_is_caught() {
        let file = b"plain text".to_vec();
        let p = build(&file, "a.txt", "N0CALL", BuildOptions::default()).unwrap();
        let mut content = p.content.clone();
        content[2] ^= 1;
        assert_eq!(
            finish(p.file_id, &p.record, &content),
            Err(DataError::FileId)
        );
        // Content that matches its ID but not the record's checksum.
        let meta = Metadata::parse(&p.record).unwrap();
        let id = file_id(&p.record[..meta.unsigned_len], &content);
        assert_eq!(finish(id, &p.record, &content), Err(DataError::BadChecksum));
    }

    #[test]
    fn rejects_malformed_records() {
        let p = build(b"abc", "a.txt", "N0CALL", BuildOptions::default()).unwrap();
        for len in 0..p.record.len() {
            assert!(Metadata::parse(&p.record[..len]).is_err(), "{len}");
        }
        let mut longer = p.record.clone();
        longer.push(1);
        assert_eq!(Metadata::parse(&longer), Err(DataError::TrailingBytes));
        let mut flags = p.record.clone();
        flags[0] = 4;
        assert_eq!(Metadata::parse(&flags), Err(DataError::BadFlags));
    }

    #[test]
    fn rejects_bad_names_stations_and_types() {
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
        let typed = BuildOptions {
            type_hint: "text plain",
            ..opts
        };
        assert_eq!(build(b"x", "a", "N0CALL", typed), Err(DataError::BadType));
    }
}
