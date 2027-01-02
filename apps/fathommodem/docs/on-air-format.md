# FathomModem on-air format, version 3

This document defines what FathomModem sends on the air above the OFDM waveform: the frame header that every frame starts with, and what the codewords of each frame type carry. [The waveform](waveform.md) has the rest: how the bits become sound, and the tables of the codes. The test vectors at the end are checked by the round-trip tests in `fathommodem-phy`, `fathommodem-fec`, `fathommodem-link` and `fathommodem-broadcast`.

The format is frozen at version 3. A draft of [version 4](on-air-format-v4.md) adds connected sessions that can be resumed; it is off by default. Any change to anything in this document, including a meaning given to a reserved bit, takes a new version number in the frame header. A receiver drops every frame whose header carries a version it does not know.

Version 2 added the robust profile, control frames on it, and two data modes on it at the bottom of the mode ladder. Version 3 added the 500 Hz and 2800 Hz profiles, profile values 2 and 3. Everything else is as in version 2, apart from the version number: the link protocol and its mode ladder still use only the 2300 Hz and robust profiles, and broadcast and datagram frames may use any profile.

Nothing in this format is encrypted or obscured. Every frame type carries the sending station's callsign as plain ASCII at regular intervals (see [Station identification](#station-identification)). An optional ed25519 signature on broadcasts proves who sent a file; it hides nothing. The carriers of the widest profile span 2719 Hz, and its signal stays inside 2.8 kHz at the points 26 dB down.

## Conventions

- Bits are sent most significant first, bytes in order.
- Integers of more than one byte are big-endian.
- Callsigns are 3 to 10 characters of `A`-`Z`, `0`-`9` and `/`, with at least one letter and one digit. A callsign field is 10 bytes of ASCII padded with zero bytes.
- CRC-8: polynomial `x^8 + x^2 + x + 1` (0x07), initial value 0, not reflected, no final xor. Check value over the ASCII bytes `123456789`: `0xF4`.
- CRC-16: polynomial 0x1021, initial value 0xFFFF, not reflected, no final xor. Check value: `0x29B1`.
- CRC-32: reflected polynomial 0xEDB88320, initial value and final xor 0xFFFFFFFF, as zip and Ethernet use. Check value: `0xCBF43926`.

## Frame on the air

A frame is, in order: a synchronisation preamble, a reference symbol, the header symbols, the payload symbols and a short silence. [The waveform](waveform.md) defines the carriers, pilots, preamble and whitening sequence. There are four profiles. The 2300 Hz and robust profiles share their carriers; the 500 Hz and 2800 Hz profiles each have their own:

| | 2300 Hz profile | Robust profile | 500 Hz profile | 2800 Hz profile |
|---|---|---|---|---|
| Profile field | 0 | 1 | 2 | 3 |
| Carriers | 73, 31.25 Hz apart | as 2300 Hz | 31, 15.625 Hz apart | 87, 31.25 Hz apart |
| Centre | 1500 Hz | 1500 Hz | 1500 Hz | 1625 Hz |
| Width of the carriers | 2281 Hz (360 to 2641 Hz) | as 2300 Hz | 484 Hz (1258 to 1742 Hz) | 2719 Hz (266 to 2984 Hz) |
| Symbol, of which cyclic prefix | 37 ms, 5 ms | as 2300 Hz | 69 ms, 5 ms | as 2300 Hz |
| Pilots | every 4th carrier and the last | as 2300 Hz | every 6th carrier and the last | every 4th carrier and the last |
| Data carriers | 54 | 54 | 25 | 64 |
| Preamble | 6 periods of 16 ms | 12 periods of 16 ms | 6 periods of 32 ms | 6 periods of 16 ms |
| Reference symbol | QPSK from bit 37 of the pseudo-random sequence | QPSK from bit 263 | QPSK from bit 396 | QPSK from bit 229 |
| Header symbols | 3 | 8 | 5 | 3 |
| Header rotation | 0 | 27 | 0 | 0 |
| Extra parity with each codeword | none | increments 1 to 3 | none | none |

Carrier `i` of a profile sits at the centre plus `(i - (carriers - 1) / 2)` carrier spacings. The 2300 Hz and robust profiles' reference symbols differ so that a receiver tells those two apart before it reads the header; the others differ in their carriers as well. The robust profile spends its longer preamble and header on finding frames and reading headers at lower SNR, and its extra parity on decoding them.

The 48-bit frame header is coded with a rate 1/2 convolutional code, constraint length 7, generators 171 and 133 (octal), started in the zero state and flushed with 6 zero bits: 108 coded bits. The header symbols' data carriers (162 in the 2300 Hz profile, 432 in the robust profile, 125 in the 500 Hz profile, 192 in the 2800 Hz profile) carry the coded bits: slot `j` carries coded bit `(j + r * floor(j / 108)) mod 108`, where `r` is the profile's header rotation. In the 2300 Hz, 500 Hz and 2800 Hz profiles that is the coded bits in order, starting again from the first, so 54, 17 and 84 coded bits go out twice. In the robust profile every coded bit goes out four times, in four different symbols and on carriers about 850 Hz apart. Each slot is whitened and sent in BPSK.

The payload is the frame's `blocks` codeword slots. In a frame with redundancy version 0, each slot holds one LDPC codeword: its information bits followed by its parity bits, information bytes most significant bit first. In the robust profile the slot goes on with increments 1, 2 and 3 of the codeword's extra parity (see [Extra parity](#extra-parity)), so it is four times as long and the code rate is a quarter of the one named in the header. In a frame with redundancy version 1 to 3, each slot instead holds that increment of extra parity for a codeword already sent (see [Extra parity](#extra-parity)); an increment is as long as the codeword. The slots are interleaved together by the [interleaver](waveform.md#interleaver) for `blocks` codewords of that length, then whitened and mapped onto the payload carriers.

## Frame header

| Byte | Bits | Field |
|---|---|---|
| 0 | 7-4 | Format version: 3 |
| 0 | 3-0 | Frame type |
| 1 | 7-5 | Profile |
| 1 | 4-2 | Modulation |
| 1 | 1-0 | Codeword length |
| 2 | 7-5 | Code |
| 2 | 4-0 | Codewords in the frame, 1 to 31 |
| 3 | 7-0 | Sequence number |
| 4 | 7-4 | Flags: reserved, zero |
| 4 | 3-2 | Redundancy version |
| 4 | 1-0 | Reserved for retransmission fields, zero |
| 5 | 7-0 | CRC-8 of bytes 0 to 4 |

A receiver drops the frame if the CRC fails, the version is not 3, a field holds a value not listed below, a reserved bit is set, or the frame has no codewords.

| Field | Values |
|---|---|
| Frame type | 0 ARQ data, 1 control, 2 broadcast, 3 datagram |
| Profile | 0 the 2300 Hz profile, 1 the robust profile, 2 the 500 Hz profile, 3 the 2800 Hz profile |
| Modulation | 0 BPSK, 1 QPSK, 2 16-QAM, 3 64-QAM |
| Codeword length | 0 short (768 bits), 1 medium (1536 bits), 2 long (2304 bits) |
| Code | 0 none (raw bits), 1 LDPC rate 1/2, 2 rate 2/3, 3 rate 3/4, 4 rate 5/6 |
| Redundancy version | 0 a first transmission of each codeword; 1 to 3 that increment of extra parity for codewords already sent |

The LDPC codes are the quasi-cyclic codes of [the waveform](waveform.md#ldpc-codes); the codeword length and code fields pick one. Only ARQ data frames may have a redundancy version other than 0; a receiver drops a frame of any other type that has one. A frame on the robust profile already carries increments 1 to 3, so a receiver drops one with a redundancy version other than 0.

### Extra parity

Each LDPC code can be extended by up to three increments of extra parity, so that a sender can answer a failed codeword with new parity bits instead of the same codeword again. The receiver keeps the soft values of the first transmission and decodes it together with every increment it has, as one longer code of rate `r/2`, `r/3` or `r/4` for a code of rate `r`. The first transmission is the same codeword whether or not increments follow, so the codes form a rate-compatible family and a frame with redundancy version 0 never changes.

The codes are protograph codes. The first transmission's base matrix has 24 block columns. Each increment adds 24 block rows and 24 block columns. Block row `j` of increment `i` checks a few block columns of the first transmission, each with a cyclic shift, and block column `24 i + j`, with shift 0. That column takes part in no other check, so increment `i`'s parity block `j` is the sum of the checked columns of the first transmission, each rotated by its shift: bit `k` of the block is the sum of bits `(k + shift) mod z` of each checked column. The rows and shifts are in the [tables of the codes](waveform.md#tables-of-the-codes). Shifts are given for a lifting size of 96 and scale down as `shift * z / 96`, as for the first transmission. Increments are independent: a receiver that missed increment 1 can still use increment 2.

A frame with redundancy version `i` has the same code and codeword length as the frame whose codewords it extends; its modulation and number of slots may differ. Which earlier codeword each slot extends is up to the frame type; for ARQ data frames it is defined by the link protocol, and in this version the link protocol sends no extra parity in separate frames yet.

The sequence number's meaning depends on the frame type:

- ARQ data: bits 7-4 the burst number modulo 16, bits 3-1 the frame's index in the burst, bit 0 set on the burst's last frame.
- Control and datagram: 0.
- Broadcast: counts the sender's broadcast frames modulo 256.

## ARQ data and control frames

These frames belong to a connected session between two stations. Each codeword's information bytes hold one link message. Control frames come in two formats, both BPSK with rate 1/2 short codewords:

- Robust: on the robust profile, each message once, with its extra parity. Connect, connect accept, disconnect and disconnect accept messages always use it, and so does every other control frame unless the link is good.
- Fast: on the 2300 Hz profile, each message twice in a row, so a receiver adds up both copies' soft values before decoding. A station in a session may use it for acknowledgement, turn, break and identification messages when it hears the other station well (the reference implementation's rule: no control message of the session lost so far, and a reported SNR on the last frame heard of 8 dB or more, or of 2 dB or more once its last two data bursts received each decoded in full the first time).

A receiver tells the two apart by the header's profile field. ARQ data frames use a mode from the ladder below and carry data messages.

A link message starts with its kind byte and ends with a CRC-16 of every byte before the CRC, in the last two bytes of the codeword. Unused bytes in between are zero. An all-zero codeword is fill and has no CRC.

| Kind | Message | Fields after the kind byte |
|---|---|---|
| 0 | Fill | none |
| 1 | Connect request | session (1), from call (10), to call (10), top mode (1) |
| 2 | Connect accept | session (1), from call (10), to call (10), first mode (1) |
| 3 | Data | session (1), flags (1, zero), offset (4), length n (1), n bytes |
| 4 | Acknowledgement | session (1), burst (1), decoded map (8), prefix (4), mode (1), SNR (1), flags (1) |
| 5 | Disconnect | session (1), from call (10), to call (10) |
| 6 | Disconnect accept | session (1), from call (10), to call (10) |
| 7 | Identification | from call (10) |
| 8 | Turn | session (1), mode (1), flags (1) |
| 9 | Break | session (1), flags (1) |

- Each station's data is one byte stream for the whole session. A data message's offset counts from the start of the sending station's stream.
- An acknowledgement's decoded map has bit `i` set when codeword `i` of the burst decoded; the prefix says every byte before it has arrived; the mode is the one the sender is to use next; the SNR is in signed half-decibel steps. Flags: bit 0 the acknowledging station wants the channel, bit 1 it has data waiting.
- A turn message hands over the channel and names the mode of the other station's first burst. Flags: bit 0 the station handing over still has data waiting.
- A break message asks the station holding an idle channel to hand it over. Flags: bit 0 the asking station has data waiting.

Modes, by the index sent in these messages:

| Mode | Profile | Modulation | Code | Codeword | Codewords per frame |
|---|---|---|---|---|---|
| 0 | robust | BPSK | 1/2 with increments 1 to 3 | medium | 1 |
| 1 | robust | QPSK | 1/2 with increments 1 to 3 | medium | 2 |
| 2 | 2300 Hz | BPSK | 1/2 | medium | 2 |
| 3 | 2300 Hz | QPSK | 1/2 | long | 2 |
| 4 | 2300 Hz | QPSK | 2/3 | long | 2 |
| 5 | 2300 Hz | QPSK | 3/4 | long | 3 |
| 6 | 2300 Hz | 16-QAM | 1/2 | long | 4 |
| 7 | 2300 Hz | 16-QAM | 2/3 | long | 4 |
| 8 | 2300 Hz | 16-QAM | 3/4 | long | 4 |
| 9 | 2300 Hz | 64-QAM | 2/3 | long | 6 |
| 10 | 2300 Hz | 64-QAM | 3/4 | long | 6 |
| 11 | 2300 Hz | 64-QAM | 5/6 | long | 6 |

## Broadcast frames

A broadcast sends one file to every station that hears it. Receivers never ask for anything. Broadcast and datagram frames use one of two formats:

| Format | Modulation | Code | Codeword | Information bytes |
|---|---|---|---|---|
| Robust | BPSK | 1/2 | long | 144 |
| Fast | QPSK | 1/2 | medium | 96 |

Each codeword's information bytes hold one packet: the kind byte first, a CRC-16 of every byte before it in the last two bytes. An all-zero codeword is fill.

### Data packet

| Bytes | Field |
|---|---|
| 1 | Kind: 1 |
| 4 | File ID |
| 1 | Source block |
| 3 | Encoding symbol index within the block |
| 2 | K: source symbols in the block |
| 2 | T: symbol size, in bytes |
| 4 | Total size of the content, in bytes |
| T | The encoding symbol |
| 2 | CRC-16 |

T is normally the codeword's information bytes less 19. If it is smaller, zero bytes fill the space before the CRC.

### Metadata packet

| Bytes | Field |
|---|---|
| 1 | Kind: 2 |
| 4 | File ID |
| 1 | Segment index, from 0 |
| 1 | Segment count |
| n | The segment: the codeword's information bytes less 9 |
| 2 | CRC-16 |

The metadata record is cut into segments that fill the packets, the last one padded with zeros. A receiver joins the segments in index order; anything after the record must be zero.

The sender sends every metadata packet at the start of each over and again before every 32 data packets, so a station that tunes in late gets the file name and the sending station's callsign.

### Metadata record

| Bytes | Field |
|---|---|
| 1 | Flags: bit 0 the content is zstd-compressed, bit 1 signed; the others zero |
| 4 | Size of the file, in bytes, before any compression (at most 64 MiB) |
| 4 | CRC-32 of the file |
| 1 + n | Sending station's callsign, ASCII, length first (1 to 32 bytes) |
| 1 + n | File name, UTF-8, length first (1 to 255 bytes; no control characters, `/` or `\`, and not `.` or `..`) |
| 1 + n | Type hint, such as a MIME type, printable ASCII, length first (0 to 64 bytes) |
| 32 | ed25519 public key, when the signed bit is set |
| 64 | ed25519 signature, when the signed bit is set |

The content is what the fountain code carries: the file, or its zstd compression (a standard zstd frame) when the compressed bit is set. A sender compresses only when that makes the content smaller.

The file ID is the first four bytes, read big-endian, of the SHA-256 of the record without its signature (but with the public key, when signed) followed by the content. A receiver checks it once the file is complete. Sending the same file the same way again gives the same ID, so packets from both transmissions combine.

The signature is ed25519 over the ASCII string `fathommodem broadcast v1` and one zero byte, then the record without its signature, then the content. The public key is the key ID: a receiver can check the signature without a key list, and decides whether to trust the key by comparing it with keys it knows. A receiver checks the signature with the strict ed25519 rules, and still hands over a file whose signature fails, marked as such.

### Fountain code

The content is cut into symbols of T bytes, the last one padded with zeros. With S symbols in all, there are `B = ceil(S / 1024)` source blocks (at most 256); block `b` has `floor(S / B)` symbols, plus one when `b < S mod B`, and the blocks take the symbols in order.

Encoding symbol `e` of a block with K source symbols is source symbol `e` when `e < K`. Otherwise it is the sum over GF(256) of `c_i` times source symbol `i`, for `i` from 0 to K - 1. GF(256) is GF(2)[x] modulo `x^8 + x^4 + x^3 + x^2 + 1` (0x11D); addition is exclusive or.

The coefficients `c_0 .. c_(K-1)` come from 64-bit arithmetic, all operations modulo 2^64:

1. `x = (file_id << 32) | (block << 24) | e`.
2. Mix: `x ^= x >> 31; x *= 0x2545F4914F6CDD1D; x ^= x >> 29; x *= 0x9E3779B97F4A7C15; x ^= x >> 32`.
3. `state = x | 1`.
4. For each group of 8 coefficients: `state ^= state << 13; state ^= state >> 7; state ^= state << 17`, then the next 8 coefficients are the bytes of `state * 0x2545F4914F6CDD1D`, least significant first. The last group may use fewer than 8.
5. If every coefficient is zero, `c_(e mod K)` is 1.

A sender sends the source symbols first and repair symbols after them, taking the blocks in turn.

## Datagram frames

A datagram is one short unacknowledged message in one frame of a broadcast format, up to 4 codewords. The information bytes of the frame's codewords, joined in order, are:

| Bytes | Field |
|---|---|
| 10 | Source callsign |
| 10 | Destination callsign, or all zero for every station |
| 1 | Port: which program or message type it is for |
| 2 | Length of the data, n |
| n | The data |
| 4 | CRC-32 of everything before it |
| rest | Zero padding to the end of the last codeword |

A receiver drops a datagram frame unless every codeword decodes, the CRC holds and the padding is zero. A sender sends each datagram frame twice in a row, and a receiver passes on one copy. The largest datagram is 357 bytes, which fits four codewords of the Fast format.

## Station identification

- Control frames: the connect and disconnect messages carry both callsigns, and a station in a long session sends an identification message at least every 10 minutes. A station whose session ends without the disconnect exchange sends one identification message as its last transmission.
- Broadcast frames: the metadata record carries the sending station's callsign, and it opens every over. The last over also ends with it.
- Datagram frames: every datagram carries the sending station's callsign.

## Test vectors

Bytes are in hexadecimal.

### Frame headers

| Frame | Header bytes |
|---|---|
| ARQ data, 16-QAM, rate 3/4, long, 4 codewords, sequence 201 | `30 0A 64 C9 00 F4` |
| Control, fast format, BPSK, rate 1/2, short, 2 codewords, sequence 0 | `31 00 22 00 00 A1` |
| Broadcast, BPSK, rate 1/2, long, 4 codewords, sequence 7 | `32 02 24 07 00 3D` |
| Datagram, QPSK, rate 1/2, medium, 1 codeword, sequence 0, redundancy version 2 | `33 05 21 00 08 AE` |
| Control, robust profile, BPSK, rate 1/2, short, 1 codeword, sequence 0 | `31 20 21 00 00 D2` |
| ARQ data, robust profile, QPSK, rate 1/2, medium, 2 codewords, sequence 0x13 (mode 1) | `30 25 22 13 00 2B` |
| Broadcast, 500 Hz profile, BPSK, rate 1/2, long, 1 codeword, sequence 5 | `32 42 21 05 00 4C` |
| ARQ data, 2800 Hz profile, 16-QAM, rate 3/4, long, 4 codewords, sequence 0x21 | `30 6A 64 21 00 4A` |

All are on the 2300 Hz profile unless they say otherwise. The fourth is a valid header but not a frame a version 3 sender makes; it pins down where the redundancy version goes. So is the last: the link protocol does not use the 2800 Hz profile in this version.

### Link messages

Connect request, session 7, from N0CALL to K1AMXT, top mode 9, in a short rate 1/2 codeword (48 information bytes):

```
01 07 4E 30 43 41 4C 4C 00 00 00 00 4B 31 41 4D
58 54 00 00 00 00 09 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 AB 80
```

Acknowledgement, session 7, burst 3, codewords 0 to 3 decoded, prefix 1200, mode 4, SNR -4.5 dB, wants the channel, no data waiting (48 bytes):

```
04 07 03 00 00 00 00 00 00 00 0F 00 00 04 B0 04
F7 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 1A 30
```

Identification from K1AMXT (48 bytes):

```
07 4B 31 41 4D 58 54 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 0C F9
```

Data, session 7, offset 1200, the ASCII text `QTC 1 FN31`, in a medium rate 1/2 codeword (96 bytes, modes 0 and 2):

```
03 07 00 00 00 04 B0 0A 51 54 43 20 31 20 46 4E
33 31 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 60 E0
```

### Broadcast

The file `hello.txt` is the 33-byte line `N0CALL test bulletin, grid FN31.` with a line feed, four times (132 bytes), sent by N0CALL with type hint `text/plain`, not compressed, not signed, in the Fast format (96-byte packets, T = 77, so K = 2 in one block).

Metadata record (37 bytes):

```
00 00 00 00 84 8D 27 D8 97 06 4E 30 43 41 4C 4C
09 68 65 6C 6C 6F 2E 74 78 74 0A 74 65 78 74 2F
70 6C 61 69 6E
```

File ID: `9E 5A D5 24`.

Metadata packet, segment 0 of 1:

```
02 9E 5A D5 24 00 01 00 00 00 00 84 8D 27 D8 97
06 4E 30 43 41 4C 4C 09 68 65 6C 6C 6F 2E 74 78
74 0A 74 65 78 74 2F 70 6C 61 69 6E 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 E0 7E
```

Data packet, block 0, symbol 0 (a source symbol):

```
01 9E 5A D5 24 00 00 00 00 00 02 00 4D 00 00 00
84 4E 30 43 41 4C 4C 20 74 65 73 74 20 62 75 6C
6C 65 74 69 6E 2C 20 67 72 69 64 20 46 4E 33 31
2E 0A 4E 30 43 41 4C 4C 20 74 65 73 74 20 62 75
6C 6C 65 74 69 6E 2C 20 67 72 69 64 20 46 4E 33
31 2E 0A 4E 30 43 41 4C 4C 20 74 65 73 74 38 1B
```

Data packet, block 0, symbol 4 (a repair symbol; its coefficients are 243 and 86):

```
01 9E 5A D5 24 00 00 00 04 00 02 00 4D 00 00 00
84 DF 1A 32 1C CF 13 71 97 50 43 6F 82 75 64 4E
2F C8 3A C4 8B 5A 2D B9 76 FB 84 E0 ED DF F2 56
15 4A DF 1A 32 1C CF 13 71 97 50 43 6F 82 75 64
4E 2F C8 3A C4 8B 5A 2D FE 6D 25 F6 0B 06 CD 88
73 D0 30 CD 80 1E E5 36 36 0B 7D 05 9E 7D 2F B1
```

These three packets are enough to rebuild the file.

### Datagram

From N0CALL to K1AMXT, port 7, the ASCII text `e2e4`, in one Fast codeword (96 bytes, 64 zero bytes not shown at the end):

```
4E 30 43 41 4C 4C 00 00 00 00 4B 31 41 4D 58 54
00 00 00 00 07 00 04 65 32 65 34 9C 3A 84 42 00
```

### Extra parity

Short codewords, rate as listed, with information byte `i` equal to `(37 i + 1) mod 256`. The first 8 bytes of each increment:

| Code | Increment 1 | Increment 2 | Increment 3 |
|---|---|---|---|
| Rate 1/2 | `5E C7 6B 0E 69 7B 0C 3A` | `B1 90 D8 72 25 59 D6 F2` | `5C 5D 0E B1 11 5B 47 96` |
| Rate 2/3 | `EE C7 B8 5D A7 86 40 51` | `33 7A 73 5B 02 81 F0 23` | `4C 58 31 45 7D 91 4E 4E` |
| Rate 3/4 | `92 18 6E 4D FF 68 F8 ED` | `C4 F0 FC 62 FA C0 4C 7A` | `F0 A8 45 3E 75 F4 C1 4B` |
| Rate 5/6 | `F2 00 E8 4B AD BB 3A 99` | `89 B9 86 62 DE A5 B0 B1` | `9B 42 23 C8 63 38 38 86` |
