//! What a frame says about itself, and the packets of a file in the frames.

use std::collections::BTreeMap;

use super::code::Points;

/// A checksum with ones at the start and inverted at the end.
fn check(bytes: &[u8], bits: u32, polynomial: u32) -> u32 {
    let (top, mask) = (1 << (bits - 1), (1u64 << bits) as u32 - 1);
    let mut register = mask;
    for byte in bytes {
        for n in (0..8).rev() {
            let out = register & top != 0;
            register = register << 1 & mask;
            if out != (byte >> n & 1 == 1) {
                register ^= polynomial;
            }
        }
    }
    !register & mask
}

fn check_16(bytes: &[u8]) -> u16 {
    check(bytes, 16, 0x1021) as u16
}

/// The checksum at the end of a part fits.
fn whole(group: &[u8]) -> bool {
    group
        .split_last_chunk()
        .is_some_and(|(told, sum)| check_16(told).to_be_bytes() == *sum)
}

fn bytes_of(bits: &[bool]) -> Vec<u8> {
    let whole = bits.chunks_exact(8);
    whole
        .map(|b| b.iter().fold(0, |sum, bit| sum << 1 | u8::from(*bit)))
        .collect()
}

pub(super) fn bits_of(bytes: &[u8]) -> impl Iterator<Item = bool> + '_ {
    bytes
        .iter()
        .flat_map(|byte| (0..8).rev().map(move |n| byte >> n & 1 == 1))
}

/// How the data of a signal is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Form {
    /// 2.5 kHz wide, or 2.3 kHz.
    pub wide: bool,
    /// Spread over two seconds, or not.
    pub long: bool,
    pub points: Points,
    /// More of the signal corrects errors.
    pub strong: bool,
}

/// The description in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Description {
    /// 0 to 2.
    pub frame: usize,
    pub form: Form,
    /// Speech or text in place of a file.
    pub audio: bool,
    /// The letters of the callsign that this frame brings, or 0.
    pub letters: [u8; 3],
}

impl Description {
    pub fn bits(&self) -> Vec<bool> {
        let mut all: Vec<bool> = Vec::new();
        let mut put = |value: u8, bits: u32| {
            all.extend((0..bits).rev().map(|n| value >> n & 1 == 1));
        };
        put([3, 1, 2][self.frame], 2);
        put(u8::from(self.form.wide), 1);
        put(u8::from(!self.form.long), 1);
        put(u8::from(self.form.points != Points::SixtyFour), 1);
        // Here 0 is the stronger code.
        put(u8::from(!self.form.strong), 1);
        put(u8::from(!self.audio), 1);
        put(0, 2);
        put(u8::from(self.form.points == Points::Four), 1);
        self.letters.iter().for_each(|letter| put(*letter, 7));
        put(0, 8);
        put(0, 1);
        let sum = check(&bytes_of(&all), 8, 0x1D) as u8;
        all.extend(bits_of(&[sum]));
        all
    }

    pub fn read(bits: &[bool]) -> Option<Self> {
        let bytes = bytes_of(bits);
        let (sum, told) = bytes.split_last()?;
        if check(told, 8, 0x1D) as u8 != *sum {
            return None;
        }
        let number = |range: std::ops::Range<usize>| {
            bits[range]
                .iter()
                .fold(0, |sum, bit| sum << 1 | u8::from(*bit))
        };
        let audio = !bits[6];
        let points = match (bits[4], bits[9]) {
            (false, _) => Points::SixtyFour,
            (true, true) if !audio => Points::Four,
            (true, _) => Points::Sixteen,
        };
        Some(Self {
            frame: [0, 1, 2, 0][usize::from(number(0..2))],
            form: Form {
                wide: bits[2],
                long: !bits[3],
                points,
                strong: !bits[5],
            },
            audio,
            letters: [number(10..17), number(17..24), number(24..31)],
        })
    }
}

/// A file as it comes together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    /// Names it until another sender uses the same number.
    pub id: u16,
    /// Empty until its header came.
    pub name: String,
    /// How many parts came, and of how many, when that is known.
    pub parts: usize,
    pub of: Option<usize>,
    /// The parts that are missing, as far as it is known.
    pub missing: Vec<usize>,
    /// All of it, once every part came, or enough of them to work out the rest.
    pub data: Option<Vec<u8>>,
}

impl File {
    /// The name without what a file system or a shell could trip over. What is
    /// no picture and no text gets another ending, so that nothing runs it.
    #[must_use]
    pub fn safe_name(&self) -> String {
        const KNOWN: [&str; 8] = ["bmp", "gif", "jp2", "jpeg", "jpg", "png", "txt", "webp"];
        let plain = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        let name = self.name.chars().take(80);
        let name: String = name.map(|c| if plain(c) { c } else { '_' }).collect();
        let name = name.trim_start_matches('.');
        match name.rsplit_once('.') {
            Some((stem, ending)) if KNOWN.contains(&&*ending.to_ascii_lowercase()) => {
                format!("{}.{ending}", if stem.is_empty() { "file" } else { stem })
            }
            _ if name.is_empty() => "file.bin".into(),
            _ => format!("{name}.bin"),
        }
    }

    /// Not a file but another station that asks for the parts it misses.
    #[must_use]
    pub fn is_request(&self) -> bool {
        self.name == "bsr.bin"
    }
}

#[derive(Default)]
struct Parts {
    name: String,
    size: Option<usize>,
    parts: BTreeMap<usize, Vec<u8>>,
    of: Option<usize>,
    done: bool,
}

/// Puts files together from the packets in the frames.
#[derive(Default)]
pub(super) struct Files {
    group: Option<(u8, Vec<u8>)>,
    files: BTreeMap<u16, Parts>,
    /// The ones heard last, newest at the end.
    recent: Vec<u16>,
}

/// Most files that are kept in parts.
const KEPT: usize = 6;
/// Most bytes in parts of one file.
const LARGEST: usize = 4 << 20;

impl Files {
    /// Take the bits of a frame. Nothing when the packet is damaged.
    /// Otherwise the file that it belongs to, if it brought something new.
    pub fn packet(&mut self, bits: &[bool]) -> Option<Option<File>> {
        let bytes = bytes_of(bits);
        let (packet, sum) = bytes.split_at_checked(bytes.len().checked_sub(2)?)?;
        if packet.is_empty() || check_16(packet).to_be_bytes() != sum {
            self.group = None;
            return None;
        }
        let head = packet[0];
        let (first, last, padded, turn) =
            (head & 0x80 > 0, head & 0x40 > 0, head & 8 > 0, head & 7);
        let held = if padded {
            let length = usize::from(*packet.get(1)?);
            // Other programs also pad more than 255 bytes, which the length
            // cannot tell. Then the part's checksum only fits the longer one.
            let longer = packet.get(2..258 + length);
            match longer {
                Some(longer) if first && last && whole(longer) => longer,
                _ => packet.get(2..2 + length)?,
            }
        } else {
            &packet[1..]
        };
        let group = match self.group.take() {
            _ if first => held.to_vec(),
            Some((before, mut group)) if (before + 1) % 8 == turn => {
                group.extend_from_slice(held);
                group
            }
            _ => return Some(None),
        };
        if !last {
            if group.len() < 1 << 14 {
                self.group = Some((turn, group));
            }
            return Some(None);
        }
        Some(self.group(&group))
    }

    fn group(&mut self, group: &[u8]) -> Option<File> {
        let head = *group.first()?;
        let mut rest = group;
        if head & 0x40 > 0 {
            let (told, sum) = group.split_at_checked(group.len().checked_sub(2)?)?;
            if check_16(told).to_be_bytes() != sum {
                return None;
            }
            rest = told;
        }
        rest = rest.get(if head & 0x80 > 0 { 4 } else { 2 }..)?;
        // The number of the part, and whether it is the last.
        let (mut number, mut last) = (0, true);
        if head & 0x20 > 0 {
            number = usize::from(rest[..].first()? & 0x7F) << 8 | usize::from(*rest.get(1)?);
            last = rest[0] & 0x80 > 0;
            rest = &rest[2..];
        }
        let mut id = 0;
        if head & 0x10 > 0 {
            let access = *rest.first()?;
            let length = usize::from(access & 15);
            if access & 0x10 > 0 && length >= 2 {
                id = u16::from_be_bytes([*rest.get(1)?, *rest.get(2)?]);
            }
            rest = rest.get(1 + length..)?;
        }
        let size = usize::from(rest.first()? & 0x1F) << 8 | usize::from(*rest.get(1)?);
        let part = rest.get(2..2 + size)?;
        match head & 15 {
            3 => self.header(id, part),
            4 => self.part(id, number, last, part),
            _ => None,
        }
    }

    fn file(&mut self, id: u16) -> &mut Parts {
        self.recent.retain(|other| *other != id);
        self.recent.push(id);
        if self.recent.len() > KEPT {
            let old = self.recent.remove(0);
            self.files.remove(&old);
        }
        self.files.entry(id).or_default()
    }

    fn header(&mut self, id: u16, bytes: &[u8]) -> Option<File> {
        let start: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
        let size = (u32::from_be_bytes(start) >> 4) as usize;
        let mut rest = bytes.get(7..)?;
        let mut name = None;
        while let Some((kind, more)) = rest.split_first() {
            let (skip, length) = match kind >> 6 {
                0 => (0, 0),
                1 => (0, 1),
                2 => (0, 4),
                _ => match more {
                    [long, low, ..] if long & 0x80 > 0 => {
                        (2, usize::from(long & 0x7F) << 8 | usize::from(*low))
                    }
                    [short, ..] => (1, usize::from(*short)),
                    [] => break,
                },
            };
            let Some(field) = more.get(skip..skip + length) else {
                break;
            };
            if kind & 0x3F == 12 && field.len() > 1 {
                name = Some(
                    field[1..]
                        .iter()
                        .map(|b| char::from(*b))
                        .collect::<String>(),
                );
            }
            rest = &more[skip + length..];
        }
        let name = name?;
        let file = self.file(id);
        if file.name == name && file.size == Some(size) {
            return None;
        }
        if !file.name.is_empty() {
            // Another file with the same number.
            *file = Parts::default();
        }
        file.name = name;
        file.size = Some(size);
        self.news(id)
    }

    fn part(&mut self, id: u16, number: usize, last: bool, bytes: &[u8]) -> Option<File> {
        let file = self.file(id);
        // The same number with other contents is another file.
        if file.parts.get(&number).is_some_and(|old| old != bytes) {
            let parts = Parts::default();
            *file = parts;
        } else if file.parts.contains_key(&number) {
            return None;
        }
        let held: usize = file.parts.values().map(Vec::len).sum();
        if held + bytes.len() > LARGEST {
            return None;
        }
        file.parts.insert(number, bytes.to_vec());
        if last {
            file.of = Some(number + 1);
        }
        self.news(id)
    }

    fn news(&mut self, id: u16) -> Option<File> {
        let file = self.files.get_mut(&id)?;
        if file.done {
            return None;
        }
        let end = file
            .of
            .or(file.parts.keys().last().map(|n| n + 1))
            .unwrap_or(0);
        let missing: Vec<usize> = (0..end).filter(|n| !file.parts.contains_key(n)).collect();
        let mut out = File {
            id,
            name: file.name.clone(),
            parts: file.parts.len(),
            of: file.of,
            data: None,
            missing,
        };
        if !file.name.is_empty() && file.of.is_some() {
            if out.missing.is_empty() {
                out.data = Some(file.parts.values().flatten().copied().collect());
            }
            if let Some(kind) = super::repair::kind(&out.name) {
                let whole = super::repair::repair(&file.parts, end, kind);
                out.data = None;
                if let Some((ending, data)) = whole {
                    let stem = out.name.len() - 4;
                    out.name = format!("{}.{ending}", &out.name[..stem]);
                    out.data = Some(data);
                }
            }
        }
        file.done = out.data.is_some();
        Some(out)
    }
}

/// A file ready to be sent: the bits of each frame's packet.
pub(super) struct Sending {
    header: Vec<Vec<u8>>,
    body: Vec<Vec<u8>>,
}

/// Bytes of a header in one part.
const HEADER_PART: usize = 98;

impl Sending {
    /// `room` is the bytes of a frame.
    pub fn new(name: &str, data: &[u8], room: usize) -> Self {
        let name: Vec<u8> = name.bytes().take(80).collect();
        let (mut xor, mut sum) = (0u8, 0u8);
        for (n, letter) in name.iter().enumerate() {
            xor ^= letter;
            sum = sum.wrapping_add(*letter) ^ n as u8;
        }
        let mut id = u16::from_be_bytes([sum, xor]);
        if id <= 2 {
            id += name.len() as u16;
        }
        let size = 17 + name.len();
        let ending = name.rsplit(|b| *b == b'.').next().unwrap_or(&[]);
        let subtype = match &ending.to_ascii_lowercase()[..] {
            b"gif" => 0,
            b"bmp" => 2,
            b"png" => 3,
            _ => 1u64,
        };
        let start = (data.len() as u64) << 28 | (size as u64) << 15 | 2 << 9 | subtype;
        let mut head = start.to_be_bytes()[1..].to_vec();
        head.extend([0x85, 0, 0, 0, 0, 0x46, 0, 0xCC, 1 + name.len() as u8, 0]);
        head.extend(&name);
        let groups = |kind: u8, bytes: &[u8], most: usize| {
            let count = bytes.len().div_ceil(most);
            let parts = bytes.chunks(most).enumerate();
            parts
                .map(|(n, part)| {
                    let mut group = vec![0x70 | kind, 0];
                    let last = if n + 1 == count { 0x8000 } else { 0 };
                    group.extend((n as u16 | last).to_be_bytes());
                    group.push(0x12);
                    group.extend(id.to_be_bytes());
                    group.extend((part.len() as u16).to_be_bytes());
                    group.extend(part);
                    group
                })
                .collect::<Vec<_>>()
        };
        Self {
            header: groups(3, &head, HEADER_PART),
            body: groups(4, data, room - 14),
        }
    }

    /// The packets of a whole transmission. The header comes often, because
    /// nothing can be saved without it.
    pub fn packets(&self, room: usize) -> Vec<Vec<bool>> {
        // Below 0 is the header. The start and the end are sent again to give
        // the receiver time.
        const RUN_IN: usize = 24;
        const RUN_OUT: usize = 10;
        let last = self.body.len() - 1;
        let mut groups: Vec<&[u8]> = Vec::new();
        let filler = |count: usize, groups: &mut Vec<_>| {
            let mut sent = 0;
            while sent < count {
                groups.extend(self.header.iter().map(Vec::as_slice));
                groups.push(&self.body[last][..]);
                sent += 1;
                for part in self.body.iter().take(count.saturating_sub(sent)) {
                    groups.push(part);
                    sent += 1;
                }
            }
        };
        filler(RUN_IN, &mut groups);
        for (n, part) in self.body.iter().enumerate() {
            if n % 50 == 0 {
                groups.extend(self.header.iter().map(Vec::as_slice));
                groups.push(&self.body[last]);
            }
            groups.push(part);
        }
        filler(RUN_OUT, &mut groups);
        let most = room - 3;
        let (mut turn, mut counts) = (0u8, [0u8; 2]);
        let mut out = Vec::new();
        for group in groups {
            let mut group = group.to_vec();
            let count = &mut counts[usize::from(group[0] & 15 == 4)];
            group[1] = *count << 4;
            *count = (*count + 1) % 16;
            group.extend(check_16(&group).to_be_bytes());
            let mut at = 0;
            while at < group.len() {
                let left = group.len() - at;
                let mut packet = vec![turn];
                packet[0] |= if at == 0 { 0x80 } else { 0 };
                // A full packet has no length, and a length is one byte.
                let size = if left >= most { most } else { left.min(255) };
                if size < most {
                    packet[0] |= 8;
                    packet.push(size as u8);
                }
                packet.extend(&group[at..at + size]);
                packet.resize(1 + most, 0);
                at += size;
                if at == group.len() {
                    packet[0] |= 0x40;
                }
                packet.extend(check_16(&packet).to_be_bytes());
                out.push(bits_of(&packet).collect());
                turn = (turn + 1) % 8;
            }
        }
        out
    }
}
