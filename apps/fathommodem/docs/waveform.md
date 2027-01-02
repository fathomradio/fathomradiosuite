# FathomModem waveform

This page describes the signal itself: how the bits of a frame become sound. [The on-air format](on-air-format.md) says what those bits are. Together they are enough to write a receiver that reads every frame, without looking at FathomModem's source. The waveform belongs to version 3 of the format and is as frozen as the rest of it.

The modem makes audio, and an SSB transmitter moves it to the radio frequency. Every frequency here is an audio frequency. Use upper sideband on every band: a receiver on the other sideband hears the carriers in reverse order and reads nothing.

## Notation

- Audio has `R = 8000` samples a second. `t` counts samples from the first one of the frame.
- `floor` rounds down, `mod` gives a remainder that is never negative.
- `j` is the square root of -1 in formulas that have `exp`, and a counter elsewhere.
- Bit 0 and bit 1 are written as they are sent in [the format](on-air-format.md): most significant bit first.

## Carriers

A signal has `C` carriers, `D` hertz apart. Carrier `i`, from 0 to `C - 1`, sits at `F + d(i) * D`, where `F` is the centre and `d(i) = i - (C - 1) / 2`.

| | 2300 Hz | Robust | 500 Hz | 2800 Hz |
|---|---|---|---|---|
| Centre `F`, Hz | 1500 | 1500 | 1500 | 1625 |
| Carriers `C` | 73 | 73 | 31 | 87 |
| Spacing `D`, Hz | 31.25 | 31.25 | 15.625 | 31.25 |
| Samples in a symbol's body, `N = R / D` | 256 | 256 | 512 | 256 |
| Samples in its cyclic prefix, `G` | 40 | 40 | 40 | 40 |
| Pilot spacing `S` | 4 | 4 | 6 | 4 |
| Pilots in a symbol, `P` | 19 | 19 | 6 | 23 |
| Data carriers in a symbol | 54 | 54 | 25 | 64 |
| Periods of the preamble | 6 | 12 | 6 | 6 |
| Header symbols `H` | 3 | 8 | 5 | 3 |
| Start of the reference symbol in the sequence, `Q` | 37 | 263 | 396 | 229 |

Carrier `i` is a pilot if `i` is a multiple of `S`, or if it is the last one. All others carry data. Every symbol has the same pilots.

## From carriers to sound

A frame is a row of blocks with no space between them:

1. the preamble, 6 or 12 periods of `N / 2` samples, with no cyclic prefix
2. the reference symbol, `G + N` samples
3. `H` header symbols, `G + N` samples each
4. the payload symbols, `G + N` samples each, as many as the payload bits need
5. 80 samples more: the falling edge of the last symbol, 16 samples, and 64 of silence.

The frames of one over follow each other directly.

Each block has one complex value `X(i)` for every carrier. A block that starts at sample `T` and has a prefix of `G` samples (0 for the preamble) is the real part of

```text
A * exp(2 pi j F t / R) * sum over i of X(i) * exp(2 pi j d(i) D (t - T - G) / R)
```

The first factor runs on through the whole frame, and starts at phase 0 with the frame. `A` is the same for the whole frame.

Each block is shaped at its edges. Its first 16 samples, `m` from 0 to 15, are multiplied by `(1 - cos(pi (m + 0.5) / 16)) / 2`. It also goes on for 16 samples after its end, multiplied by the same numbers in reverse. That tail is added to the first 16 samples of the next block. A receiver that takes `N` samples from the prefix's 17th sample on, or later within the prefix, never sees an edge.

## The pseudo-random sequence

Pilots, the reference symbol and whitening use one sequence of 511 bits. A register of 9 bits starts with all ones. For each bit of the sequence, the new bit is the exclusive or of the register's top bit (bit 8) and bit 4. The register moves up by one place and the new bit becomes its bit 0. The new bit is the output.

Below, `pn(k)` is bit `k mod 511` of the sequence, counting from 0. It starts

```text
00000111 10111110 00101110 01100100 00010010
```

It hides nothing. It only keeps long runs of equal bits from making high peaks.

## Known values

**Preamble.** Only carriers with an even `d(i)` are used, the others are 0. With `U` of them, numbered `n` from 0 upwards in frequency, each is `sqrt(C / U) * exp(j pi n^2 / U)`. Since only every other carrier is there, the sound repeats every `N / 2` samples. `U` is 37 for the 2300 Hz and robust profiles, 15 for 500 Hz and 43 for 2800 Hz.

**Reference symbol.** Carrier `i`, pilot or not, is `(a + j b) / sqrt(2)`. `a` is -1 if `pn(Q + 2 i)` is 1, otherwise 1. `b` is -1 if `pn(Q + 2 i + 1)` is 1, otherwise 1.

**Pilots.** Number the symbols from 0 for the reference symbol, so the header symbols are 1 to `H` and the payload follows. Number the pilots `q` from 0 upwards in frequency. In symbol `s`, from 1 on, pilot `q` is -1 if `pn(300 + s P + q)` is 1, otherwise 1.

## Header

The 48 bits of the header become 108 coded bits. The coder holds the last six bits, all 0 at the start. For each bit, and then for six more 0 bits, it gives two bits: the sum modulo 2 of the places that the generators 171 and 133 (octal) pick from the new bit and the six before it. The leftmost binary digit of a generator is the new bit. 171 comes first. The bits 1, 0, 1, 1 give `11 10 00 10 01 01 00 01 10 11`.

Slot `n` of the header carries coded bit `(n + r * floor(n / 108)) mod 108`, with `r` 27 for the robust profile and 0 for the others. There are `H` times the number of data carriers slots. The slot's bit is changed by exclusive or with `pn(n)`, and sent in BPSK. Slots fill the data carriers of the first header symbol upwards in frequency, then those of the next symbol.

## Payload

1. **Code.** Each codeword is coded as under [LDPC codes](#ldpc-codes). On the robust profile its three increments of extra parity follow it directly, and the whole counts as one word below.
2. **Interleave.** With `B` words of `n` bits, bit `b` of word `c` becomes bit `p(b) * B + c` of the payload. `p` is the order made by [the shuffle](#interleaver).
3. **Whiten.** Bit `k` of the payload is changed by exclusive or with `pn(200 + k)`.
4. **Map.** The bits go onto the data carriers, upwards in frequency within a symbol and then symbol by symbol, as many to a carrier as the modulation holds. If the last symbol is not full, 0 bits fill it, whitened in the same way.

### Modulation

BPSK sends bit 0 as 1 and bit 1 as -1. In the others, the first half of a carrier's bits sets the real part and the second half the imaginary part, each by this table:

| Modulation | Bits for each part | Level, from lowest to highest | Divide by |
|---|---|---|---|
| QPSK | 0, 1 | -1, 1 | `sqrt(2)` |
| 16-QAM | 00, 01, 11, 10 | -3, -1, 1, 3 | `sqrt(10)` |
| 64-QAM | 000, 001, 011, 010, 110, 111, 101, 100 | -7, -5, -3, -1, 1, 3, 5, 7 | `sqrt(42)` |

### Interleaver

`p` is a shuffle of the numbers 0 to `n - 1` that depends only on `n`. All arithmetic is on 64-bit whole numbers.

1. Start with the list 0, 1, 2 and so on up to `n - 1`, and `x = 0x9E3779B97F4A7C15 XOR n`.
2. For `i` from `n - 1` down to 1: `x ^= x << 13`, `x ^= x >> 7`, `x ^= x << 17`, then swap entries `i` and `x mod (i + 1)` of the list.

Then `p(b)` is entry `b`. For `n = 768` it starts 409, 311, 95, 213, 152, 767, 295, 411.

## LDPC codes

A codeword has 24 blocks of `z` bits: first the information bits, then the parity bits. `z` is 32, 64 or 96, for the short, medium and long codeword. A code has `M` rows of blocks: 12 for rate 1/2, 8 for 2/3, 6 for 3/4 and 4 for 5/6. So the first `24 - M` blocks are information.

An entry in row `r` and column `c` of a [table](#tables-of-the-codes) is a shift `s`, given for `z = 96`. For other sizes use `floor(s * z / 96)`. It means that check `k` of the row, from 0 to `z - 1`, includes bit `(k + s) mod z` of block `c`. A dot means that the row does not touch the block. Every check must add up to an even number.

The tables have only the information blocks. The `M` parity blocks are the same for every rate. Call them `q(0)` to `q(M - 1)`:

- `q(0)` is in row 0 with shift 1, in row `M / 2` with shift 0 and in row `M - 1` with shift 1. These shifts are the same for every size.
- `q(i)`, from 1 on, is in rows `i - 1` and `i` with shift 0.

To encode, let `v(r)` be the sum of row `r` over the information blocks. Then `q(0)` is the sum of every `v(r)`, and each row in turn gives the next parity block.

An increment of extra parity has 24 blocks of its own. Its block `i` is the sum of the blocks of the first transmission named in row `i` of the increment, each with its shift, in the same way. Write `c:s` for block `c` with shift `s`. Blocks `c` from `24 - M` up are parity blocks of the first transmission.

## What a transmitter is free to do

A receiver does not need the following, and another transmitter may do it otherwise.

- **Peaks.** FathomModem limits the peaks of header and payload symbols. It takes one symbol's body, scales down every sample of the complex signal that is more than 6.5 dB above the mean power, and sets everything outside the carriers to 0 again. It does this three times. The carriers then have small errors, as if there were a little noise.
- **Filter.** It sends finished frames of the 2800 Hz profile through a band-pass filter of 65 taps, to stay inside 2.8 kHz. Its edges are 10 Hz outside the outer carriers. To a receiver that is part of the path, and the reference symbol and pilots measure it. It makes the frame 32 samples later.
- **Level.** The payload has an RMS value of 0.25 of full scale before the peaks are limited.

A receiver finds a frame by the repeating preamble, which also gives the error in frequency. The reference symbol gives the path's gain at every carrier and tells the robust profile from the 2300 Hz profile. The pilots follow changes after that.

## Tables of the codes

### Rate 1/2

First transmission, 12 block rows by 12 information block columns:

```text
 . 61  .  . 31  4  .  .  .  .  . 43
 . 39 29  .  .  .  .  7 21  .  .  .
57  . 16  .  .  .  . 37  .  .  .  0
 . 89  . 91  .  . 72  .  . 92  .  .
 . 69 19  . 63  .  .  .  . 43  .  .
19  .  .  . 31 25  .  .  .  . 58  .
 .  . 76  .  .  . 92  .  . 25  .  .
92  . 21  .  . 80  .  .  .  . 24  .
11 45  .  .  .  . 87  .  .  .  .  .
65  . 54  .  .  .  .  .  5  . 52  .
 . 80  . 50  .  .  . 38  .  .  . 90
32  .  . 61  .  .  .  .  0  .  .  .
```

Extra parity:

| Row | Increment 1 | Increment 2 | Increment 3 |
|---|---|---|---|
| 0 | 6:27 16:56 | 2:55 23:9 | 2:19 15:23 |
| 1 | 10:67 12:70 | 3:9 14:12 | 8:77 17:72 |
| 2 | 11:4 22:21 | 9:28 16:56 | 6:26 13:25 |
| 3 | 2:45 17:91 | 7:56 17:14 | 3:2 20:79 |
| 4 | 3:9 23:60 | 5:0 13:66 | 10:5 23:68 |
| 5 | 0:54 15:6 | 4:31 21:72 | 11:50 12:56 |
| 6 | 5:76 13:86 | 6:60 18:77 | 5:72 18:10 |
| 7 | 1:29 20:83 | 8:27 19:47 | 1:15 19:45 |
| 8 | 7:6 14:91 | 10:0 12:1 | 9:2 21:22 |
| 9 | 4:20 19:77 | 11:1 20:55 | 0:18 16:49 |
| 10 | 8:60 18:68 | 1:89 15:35 | 7:61 14:39 |
| 11 | 9:52 21:94 | 0:61 22:66 | 4:63 22:77 |
| 12 | 4:56 23:64 | 4:37 17:49 | 8:63 16:74 |
| 13 | 3:49 14:69 | 3:47 16:63 | 3:49 22:7 |
| 14 | 0:28 17:44 | 6:57 20:26 | 0:49 23:53 |
| 15 | 6:8 20:60 | 1:44 12:68 | 6:71 18:18 |
| 16 | 11:42 13:65 | 7:91 22:90 | 10:45 17:71 |
| 17 | 10:71 12:65 | 11:24 15:13 | 5:81 14:60 |
| 18 | 9:61 15:70 | 2:93 18:1 | 4:48 19:15 |
| 19 | 1:7 19:25 | 5:86 19:35 | 7:81 12:26 |
| 20 | 7:70 18:47 | 0:44 14:30 | 11:55 20:83 |
| 21 | 8:1 22:59 | 8:43 23:19 | 1:19 15:34 |
| 22 | 2:33 16:53 | 9:40 13:80 | 9:15 21:77 |
| 23 | 5:39 21:90 | 10:22 21:12 | 2:14 13:13 |

### Rate 2/3

First transmission, 8 block rows by 16 information block columns:

```text
63  . 16  . 73  .  . 23  . 43  .  .  . 43  .  .
51  . 93  . 76  .  . 95  . 85  .  . 36  .  . 73
 . 93 66 18  .  . 78  .  .  . 39 47  .  .  . 54
50 31  .  .  . 27  .  . 80  .  8 30  .  .  .  1
 . 11  .  . 22  . 88  .  . 43  .  . 25  . 43  .
92 35  .  .  . 13 46  .  .  . 94  .  . 37 64  .
60 71  . 76  .  .  . 77 50  .  .  . 39 83  .  .
80 83  . 85  . 27  .  . 46  .  . 85  .  . 88  .
```

Extra parity:

| Row | Increment 1 | Increment 2 | Increment 3 |
|---|---|---|---|
| 0 | 1:7 18:85 23:84 | 0:41 23:78 | 8:66 17:31 |
| 1 | 0:80 16:55 19:36 | 14:88 21:57 | 2:94 20:88 |
| 2 | 7:38 20:11 22:34 | 1:37 17:56 | 12:41 18:39 |
| 3 | 15:34 17:55 21:73 | 2:62 18:7 | 6:9 22:36 |
| 4 | 12:40 19:54 21:80 | 12:59 19:54 | 4:41 19:22 |
| 5 | 9:47 16:79 23:68 | 11:93 20:92 | 11:61 23:26 |
| 6 | 11:78 20:29 22:32 | 6:44 22:21 | 14:74 16:69 |
| 7 | 3:75 17:66 18:48 | 15:5 16:15 | 5:68 21:30 |
| 8 | 5:76 21:79 23:53 | 6:19 23:31 | 15:72 22:4 |
| 9 | 8:63 19:12 22:58 | 11:58 19:50 | 10:37 20:0 |
| 10 | 10:54 16:24 18:31 | 4:87 21:59 | 7:83 23:34 |
| 11 | 6:31 17:44 20:32 | 0:64 17:33 | 0:92 17:95 |
| 12 | 4:36 17:67 20:95 | 15:3 20:72 | 1:23 18:84 |
| 13 | 14:59 21:5 22:49 | 3:30 16:40 | 13:69 19:67 |
| 14 | 13:82 18:28 23:49 | 10:85 18:51 | 3:52 16:90 |
| 15 | 2:7 16:60 19:23 | 8:61 22:45 | 9:61 21:56 |
| 16 | 8:84 17:11 18:81 | 12:58 17:54 | 9:25 19:34 |
| 17 | 3:67 16:84 22:40 | 14:44 23:68 | 1:54 23:39 |
| 18 | 7:35 19:80 20:34 | 1:20 20:53 | 0:6 17:30 |
| 19 | 5:67 21:45 23:24 | 9:59 22:27 | 14:4 18:93 |
| 20 | 13:29 20:43 21:90 | 7:92 21:20 | 4:61 21:74 |
| 21 | 4:26 19:91 22:2 | 5:50 18:42 | 8:32 16:34 |
| 22 | 9:40 16:70 17:6 | 2:34 19:43 | 7:38 20:91 |
| 23 | 10:25 18:6 23:71 | 13:6 16:93 | 13:61 22:19 |

### Rate 3/4

First transmission, 6 block rows by 18 information block columns:

```text
82 24 13  . 73  .  4  .  . 34  .  . 69 63  . 39  .  .
77 32  . 74  . 23  .  . 71  . 12 39  . 75 81  .  .  3
 6 56  . 79 38  . 87  . 66  .  5  .  . 38  . 81 18  .
 . 10 19  .  . 93  . 42 27  .  . 11  7  .  1  . 56  .
 1 90  .  . 28 24  . 39  . 82  . 69 56  .  .  . 66 48
86  . 92  5  .  . 35  1  . 53 68  .  .  . 37 20  . 86
```

Extra parity:

| Row | Increment 1 | Increment 2 | Increment 3 |
|---|---|---|---|
| 0 | 10:61 14:9 21:85 | 2:45 17:53 23:74 | 0:38 18:57 |
| 1 | 1:61 2:10 19:55 | 7:29 9:29 19:65 | 14:94 22:90 |
| 2 | 7:63 8:40 18:81 | 4:37 8:80 22:16 | 13:81 23:6 |
| 3 | 0:61 15:8 23:38 | 5:43 6:9 20:36 | 6:2 20:78 |
| 4 | 6:85 11:78 22:80 | 7:24 13:47 21:5 | 11:63 21:39 |
| 5 | 5:91 12:82 20:81 | 9:53 14:57 18:60 | 4:39 19:39 |
| 6 | 13:91 17:70 23:77 | 0:5 8:14 19:12 | 9:32 19:46 |
| 7 | 3:29 16:15 21:70 | 11:83 17:51 22:7 | 10:17 21:88 |
| 8 | 4:30 9:45 20:69 | 4:18 15:84 20:56 | 8:55 23:20 |
| 9 | 5:47 7:10 19:59 | 3:9 16:75 23:32 | 16:62 18:28 |
| 10 | 14:12 16:1 18:68 | 10:1 12:8 18:16 | 2:82 22:9 |
| 11 | 0:66 11:56 22:8 | 1:73 2:58 21:87 | 12:1 20:24 |
| 12 | 4:38 9:68 20:9 | 0:30 12:9 22:69 | 9:26 19:37 |
| 13 | 2:85 8:32 23:9 | 13:31 15:59 23:74 | 11:65 21:29 |
| 14 | 12:81 15:43 19:68 | 1:51 3:58 19:42 | 2:77 18:33 |
| 15 | 13:57 17:70 18:28 | 4:66 8:82 18:24 | 17:45 23:24 |
| 16 | 3:67 6:65 21:43 | 5:12 11:76 21:20 | 10:87 22:43 |
| 17 | 1:75 10:72 22:95 | 6:15 7:7 20:74 | 1:85 20:52 |
| 18 | 1:91 16:94 20:8 | 9:40 16:15 22:35 | 3:77 22:20 |
| 19 | 6:3 14:18 23:51 | 2:75 17:0 19:46 | 8:21 21:89 |
| 20 | 12:79 15:86 18:56 | 10:59 14:25 21:57 | 7:26 20:26 |
| 21 | 3:58 5:47 19:79 | 3:65 17:8 20:68 | 15:4 23:27 |
| 22 | 11:80 13:54 22:53 | 5:87 15:14 23:70 | 12:35 18:58 |
| 23 | 0:21 10:14 21:95 | 1:40 7:21 18:87 | 14:88 19:37 |

### Rate 5/6

First transmission, 4 block rows by 20 information block columns:

```text
34 84 91 57 18  1  . 14 75  . 72 85  . 25 32 37  8  . 76 20
88 11 29 41 34  . 53  . 94 39 85  . 53 11 88  4 74 79  .  .
76 27  .  . 79 90 62 62 67 43  . 62 19  .  3 47  . 16 15 51
52 40 52 10  . 27 11 34  . 36 75  3  6 19  .  . 47 46 12 78
```

Extra parity:

| Row | Increment 1 | Increment 2 | Increment 3 |
|---|---|---|---|
| 0 | 2:62 15:13 20:49 21:93 | 9:62 18:7 21:25 | 6:79 11:26 21:39 |
| 1 | 16:52 17:38 22:17 23:61 | 10:10 15:72 23:45 | 3:20 18:62 20:59 |
| 2 | 6:67 19:13 21:63 23:40 | 14:39 17:4 20:77 | 3:47 19:36 23:15 |
| 3 | 4:6 9:90 20:20 22:1 | 3:93 6:58 22:87 | 4:76 8:35 22:85 |
| 4 | 10:91 13:82 20:25 22:15 | 1:85 5:4 21:14 | 6:95 18:11 23:24 |
| 5 | 1:46 11:19 21:82 23:5 | 7:58 13:56 23:45 | 12:4 13:47 22:92 |
| 6 | 5:65 12:62 20:92 21:4 | 3:10 16:15 22:57 | 2:47 15:4 20:47 |
| 7 | 3:16 18:56 22:80 23:94 | 1:48 4:42 20:79 | 10:73 17:62 21:29 |
| 8 | 8:91 14:9 22:74 23:68 | 6:5 8:19 20:18 | 5:83 11:17 22:24 |
| 9 | 0:50 7:66 20:67 21:24 | 13:53 18:94 23:40 | 9:43 16:31 23:47 |
| 10 | 8:18 18:84 20:54 21:94 | 7:49 10:27 21:42 | 1:85 14:16 21:32 |
| 11 | 10:33 11:40 22:17 23:85 | 2:79 14:23 22:75 | 0:38 7:29 20:51 |
| 12 | 2:51 6:83 21:81 22:7 | 0:8 5:36 20:59 | 7:32 17:90 21:79 |
| 13 | 1:2 14:67 20:51 23:74 | 11:89 19:3 23:25 | 1:14 3:29 22:43 |
| 14 | 7:56 13:73 22:38 23:73 | 9:1 15:66 21:9 | 15:30 16:7 20:11 |
| 15 | 9:18 19:69 20:2 21:68 | 12:81 17:16 22:93 | 5:77 14:63 23:14 |
| 16 | 4:3 12:45 20:79 23:46 | 1:62 7:72 23:66 | 9:72 19:90 22:54 |
| 17 | 3:21 17:78 21:11 22:92 | 5:85 19:21 21:53 | 11:61 13:48 20:63 |
| 18 | 0:2 15:64 21:3 22:40 | 9:93 13:89 22:92 | 6:88 12:34 21:19 |
| 19 | 5:83 16:20 20:45 23:30 | 10:31 12:55 20:78 | 2:5 4:71 23:93 |
| 20 | 4:20 8:87 20:82 22:46 | 2:46 14:1 21:46 | 0:9 18:50 21:43 |
| 21 | 11:89 19:32 21:92 23:70 | 0:16 16:57 23:76 | 8:95 10:25 23:4 |
| 22 | 0:72 12:74 22:11 23:70 | 15:57 17:4 22:71 | 12:73 16:22 20:36 |
| 23 | 2:80 16:80 20:12 21:48 | 4:94 8:28 20:86 | 1:83 4:91 22:89 |
