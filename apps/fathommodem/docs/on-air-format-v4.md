# FathomModem on-air format, version 4 (draft)

Version 4 is version 3 with connected sessions that can be resumed after they break, and that carry their data compressed where that helps. It is a draft: it has been tested on the channel simulator only, and it can still change until it is frozen. [Version 3](on-air-format.md) is frozen and stays the default. A station uses version 4 only when its operator or host turns it on.

Everything version 3 defines holds in version 4, except what this document says.

## Frame header

The format version field is 4. Only ARQ data and control frames exist in version 4. A receiver drops a version 4 broadcast or datagram frame; those are always version 3.

A session keeps the version of the request that opened it, in both directions, to its end. A station in a session ignores frames of the other version. A station without version 4 drops these frames by the version 3 rules, so it does not answer, and the caller may try again with a version 3 connect request.

## Messages

Version 4 has every link message of version 3 except the connect request (kind 1), and adds these. They always use the robust control format. A receiver ignores a kind that the frame's version does not have.

| Kind | Message | Fields after the kind byte |
|---|---|---|
| 10 | Resumable connect request | session (1), from call (10), to call (10), top mode (1), token (8) |
| 11 | Resume request | session (1), from call (10), to call (10), top mode (1), token (8), received (4), CRC-32 (4) |
| 12 | Resume accept | session (1), from call (10), to call (10), first mode (1), received (4), CRC-32 (4) |
| 13 | Resume refusal | session (1), from call (10), to call (10) |

- The token names the session when it is resumed. The caller picks it at random, and it is never 0. A receiver ignores a request with the token 0. It is sent in the clear and is only a name: it does not prove who is calling, any more than a callsign does.
- `received` counts the bytes of the other station's stream that the sender of the message has received in one piece from the start and passed on to its host. The CRC-32 is over exactly those bytes, and is 0 when there are none.

## Records

In version 3 a station's stream is the host's data as it is. In version 4 the stream is a row of records:

| Bytes | Field |
|---|---|
| 2 | Bit 15: the contents are compressed. Bits 14 to 0: length of the contents, n, from 1 to 4096 |
| n | The contents |

- Compressed contents are one raw DEFLATE stream (RFC 1951) with no wrapper. It decodes to 1 to 4096 bytes of the host's data and needs nothing from other records.
- Other contents are the host's data as it is.
- The data is the contents of all records in order. Record borders mean nothing to the host.
- A sender compresses only where that makes the record smaller. It may send short records, so that data arrives sooner on a slow link.
- A receiver ends the session when a length is out of range or the contents do not decode, and does not resume it.

Offsets, prefixes, `received` and the CRC-32s all count the stream, headers included. A record can be split between data messages, and a session can be resumed in the middle of one: the receiver keeps the part it has.

Everything stays readable by anyone who follows this document. Compression hides nothing.

## Opening

The called station answers a resumable connect request with a connect accept (kind 2). From there the session runs as in version 3. Each station remembers the token, the other station's callsign, both byte counts with their CRC-32s, and the bytes of its own stream that are not confirmed.

## Resuming

Either station may resume a broken session, whichever called before. Stream offsets go on from the broken session. Burst numbers, data modes and kept soft values start again.

1. The caller sends a resume request with a new session number, and repeats it like a connect request until it is answered or out of tries.
2. The called station looks for a session with that callsign and token. It may be one that broke, or one it still thinks is up, because the caller stopped without notice. It checks the caller's `received` and CRC-32 against its own stream.
3. If they match, it answers with a resume accept, and takes everything the caller has received as confirmed. If they do not match, or it has no such session, it answers with a resume refusal. A session that is up stays up after a refusal.
4. The caller checks the accept in the same way. If it matches, the caller holds the channel and sends from there. If not, it sends a resume refusal, and the called station ends the session.

The check fails when the counted bytes differ, when the count is below what the other station confirmed before, and when it is above what was ever sent. A station that refuses, or is refused, keeps what it had. It never starts again from the beginning by itself.

A station in a session with someone else, or with another token, ignores the request, as it does a connect request. A resume request repeated before the caller has sent anything gets the same accept again.

The CRC-32 finds a changed file or a damaged checkpoint. It is not a signature and does not stop someone who sets out to deceive.

## Checkpoints

How a station stores a session between programs is its own business and never goes on the air. A host saves the checkpoint together with the data it has received. If it keeps less data than the checkpoint counts, it must not resume.

## Not in this draft

Extra parity on request was measured and left out: the [roadmap](roadmap.md) has the figures.

## Test vectors

| Frame | Header bytes |
|---|---|
| ARQ data, 16-QAM, rate 3/4, long, 4 codewords, sequence 201 | `40 0A 64 C9 00 6A` |
| Control, robust profile, BPSK, rate 1/2, short, 1 codeword, sequence 0 | `41 20 21 00 00 4C` |

Resumable connect request: session 7, `N0CALL` to `K1AMXT`, top mode 9, token 0x0123456789ABCDEF:

```
0A 07 4E 30 43 41 4C 4C 00 00 00 00 4B 31 41 4D
58 54 00 00 00 00 09 01 23 45 67 89 AB CD EF 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 7E F4
```

Resume request: session 8, `N0CALL` to `K1AMXT`, top mode 9, the same token, 10 bytes received, `QTC 1 FN31`:

```
0B 08 4E 30 43 41 4C 4C 00 00 00 00 4B 31 41 4D
58 54 00 00 00 00 09 01 23 45 67 89 AB CD EF 00
00 00 0A 9D 64 50 C5 00 00 00 00 00 00 00 58 C7
```

Resume accept: session 8, `K1AMXT` to `N0CALL`, first mode 3, the same 10 bytes received:

```
0C 08 4B 31 41 4D 58 54 00 00 00 00 4E 30 43 41
4C 4C 00 00 00 00 03 00 00 00 0A 9D 64 50 C5 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 B8 64
```

Resume refusal: session 8, `K1AMXT` to `N0CALL`:

```
0D 08 4B 31 41 4D 58 54 00 00 00 00 4E 30 43 41
4C 4C 00 00 00 00 00 00 00 00 00 00 00 00 00 00
00 00 00 00 00 00 00 00 00 00 00 00 00 00 0F A0
```

Records:

- `QTC 1 FN31` as it is: `00 0A 51 54 43 20 31 20 46 4E 33 31`
- `73` followed by 98 more times `73`, compressed: any DEFLATE stream that decodes to those 198 bytes will do, such as `80 07 33 37 36 1F 06 10 00`
