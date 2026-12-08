# Decoder bench

Measured on this machine with `cargo run --release -p fathom-server -- bench` and `--practice`. The synthetic "before" column is the previous envelope decoder with the current carrier search. The practice "before" column is that same previous decoder on the cached W1AW files.

Character error rate ignores spaces. Word accuracy counts a missing or extra word. A missed synthetic station counts as a character error of 1 and a missed call.

## Why the W1AW MP3 copied poorly

The file is ordinary 8 kHz MP3. Symphonia already returns mono float at that rate, and the tone sits on 750 Hz. The elements are an 80 ms dit, which is 15 WPM character speed. The failure was in the threshold and the word spaces.

Speeds of 15 WPM and below are Farnsworth: the dit stays at 15 WPM and the pauses between letters stretch to a second or more. The threshold window is 1.25 seconds, so at 5 WPM it often holds one dit and a lot of silence. The upper quartile of that window is the noise floor. The threshold collapsed onto that floor, the gap between the two dits of I stayed marked, and I was read as T. A lone E, one dit between long pauses, was dropped. `TEXT IS` came out as `T XT TS`.

A fixed multiple of the dit then called every stretched letter pause a word space, so words came out one letter at a time.

An upload is not decoded as one buffer. The browser walks the file in slices. A slice with no callsign was handed to a second timing search that rewrote a clean reading. Slices are now 90 seconds, they overlap by 4 seconds, and a confident reading that is already free of holes is kept.

## W1AW practice

Whole file, native sample rate. Farnsworth files are 15 WPM characters. 18 WPM and above are standard timing. The tone is 750 Hz.

| File | Speed | Timing | CER before | Words before | CER after | Words after | Heard |
| --- | ---: | --- | ---: | ---: | ---: | ---: | ---: |
| 2026-03-04-05 | 5 | Farnsworth | 83% | 0% | 1% | 98% | 15 WPM |
| 2026-03-04-7.5 | 7.5 | Farnsworth | 44% | 0% | 0% | 99% | 15 WPM |
| 2026-03-04-10 | 10 | Farnsworth | 22% | 0% | 0% | 99% | 15 WPM |
| 2026-03-04-13 | 13 | Farnsworth | 7% | 71% | 0% | 99% | 15 WPM |
| 2026-03-04-15 | 15 | Farnsworth | 0% | 100% | 0% | 100% | 15 WPM |
| 2026-03-04-18 | 18 | standard | 1% | 97% | 0% | 100% | 18 WPM |
| 2026-03-03-20 | 20 | standard | 0% | 99% | 0% | 99% | 19 WPM |
| 2026-03-03-25 | 25 | standard | 0% | 99% | 0% | 99% | 25 WPM |
| 2026-03-03-30 | 30 | standard | 0% | 100% | 0% | 100% | 29 WPM |
| 2026-03-03-35 | 35 | standard | 0% | 100% | 0% | 100% | 33 WPM |
| 2026-03-03-40 | 40 | standard | 0% | 100% | 0% | 100% | 38 WPM |
| 2026-01-07-05 | 5 | Farnsworth | 86% | 0% | 1% | 98% | 15 WPM |
| 2026-01-06-20 | 20 | standard | 0% | 99% | 0% | 99% | 19 WPM |

The same 5 WPM file decoded the way an upload is, in overlapping 90 second slices, is 2% character error and 86% word accuracy. The remaining misses are words cut on a slice boundary. Heard speed at 35 and 40 WPM moved from 36 and 41 down to 33 and 38. The text at those speeds is still exact.

Qualifying-run audio is public, and the answer text is not. The run is what gets graded, so those recordings are not in this set.

## Synthetic

SNR is inside 500 Hz. The generator's noise is full-band, and the bench converts. "Before" is this table as last published, ahead of the decoder work in #14 to #35. Busted spots are 0 in every row.

| Scenario | CER before | Call before | False before | CER now | Call now | False now | First spot |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| clean, +18 dB, 22 WPM | 0% | 100% | 0% | 0% | 100% | 0% | 5.78 s |
| weak-0, 0 dB | 56% | 100% | 0% | 0% | 100% | 0% | 5.83 s |
| weak-8, -8 dB | 100% | 0% | 0% | 100% | 0% | 0% | — |
| weak-15, -15 dB | 100% | 0% | 0% | 100% | 0% | 0% | — |
| speed-10, +8 dB | 0% | 100% | 0% | 0% | 100% | 0% | 8.07 s |
| speed-50, +8 dB | 0% | 100% | 0% | 0% | 100% | 0% | 2.50 s |
| hand, jitter 0.22, +8 dB | 0% | 100% | 0% | 0% | 100% | 0% | 8.23 s |
| qsb, 0.4 Hz, depth 0.75 | 100% | 0% | 0% | 11% | 100% | 0% | 5.85 s |
| qrn, 8 crashes/s, +10 dB | 0% | 100% | 0% | 0% | 100% | 0% | 6.33 s |
| qrm-70, two calls, +6 dB | 25% | 100% | 0% | 0% | 100% | 0% | 6.21 s |
| chirp, 45 Hz, +8 dB | 0% | 100% | 0% | 0% | 100% | 0% | 5.02 s |
| pileup, six stations | 32% | 67% | 0% | 1% | 100% | 0% | 5.90 s |
| weak-6 | 100% | 0% | 0% | 56% | 100% | 0% | 5.75 s |
| weak-6 with W1AW in the prior | 100% | 0% | 0% | 56% | 100% | 0% | 5.75 s |
| ghosts, one carrier plus nine images | — | — | — | 23% | 100% | 0% | 6.28 s |

What changed, in order: a boxcar envelope (a matched filter for a keyed carrier) in place of the one-pole low-pass, votes across bandwidths, a semi-Markov segment reader, fade leveling, and a letter reader. The letter reader keeps the complex baseband, scores each mark by the phasor summed over the whole mark, reads whole letters over the Morse tree, and follows a fade. It runs only when no two looks agree on a call.

The bench has one station per row. A wider sweep (12 calls, three fists, -2 to -8 dB) shows where the floor is now: about half the calls copy at -4 dB, a quarter at -6 dB, almost none at -8 dB. A spot still needs the call after `DE`, `CQ`, or `TEST`, and the live ledger needs two copies.

## Key-click ghosts

A 20 second slice of the 20 WPM W1AW file opened 23 channels on one 750 Hz tone. The search stops at 24, which is why a loud recording shows up as a dozen or more carriers. After the tracker that slice is one channel at 750 Hz, the text is unchanged, and it adds no spot. The `ghosts` bench row is the same shape made of one carrier plus nine quieter images. It comes back as one channel. The call is copied and there is no false spot. The text is a bit dirty (about 23% character error) because the images are still in the audio. Two different fists 70 Hz apart both stay.

## A weak station beside a loud one

A 30 to 50 dB station with weaker CQs 150 to 520 Hz away, fed through the live monitor at 48 kHz (24 runs, 45 weaker stations). Before, the loud station busted most of its neighbours and the clicks made calls like `K1ANE` beside `K1ABC`: 14 of 45 neighbours spotted, 8 wrong spots. Now 32 of 45 and no wrong spots.

- The decoder's thresholds assumed the loudest carrier near full scale. A weak station 30 dB down sat far below them, and the same signal that copied cleanly alone busted beside a loud one. A clear carrier (4 times the band's noise between the loud station's elements) is now lifted to the loudest carrier's level before slicing. Noise is not lifted.
- Beside a carrier 12 dB or more louder within 1.2 kHz, each look adds a second moving average half as long. One average lets a carrier 300 Hz away through at about -30 dB; two hold it near -50 dB. Elsewhere the single average stays, because the second one smears a fading signal.
- The carrier search no longer drops a weak peak as splatter when its keying has nothing to do with the loud carrier's.
- A copy keyed letter for letter in step with a louder neighbour is that neighbour's echo, even when it busts the call into a different one.
- A copy that spells one call three ways (`N6AXTV TEST CQ N6AXTU N6AXTK`) spots none of them.

The weak sweep, the fade ledger, and 1000 noise runs match main.

## 192 kHz

Release build, 1.5 seconds, 16 stations from 800 Hz to 45% of the sample rate, +12 dB in 500 Hz. This host found 9 channels in 0.691 seconds, 76.8 ms per channel, 2.17 times realtime. That is not a Pi measurement. The letter reader costs about 15% more on a band full of weak stations; strong, copied stations never run it.

## What to try next

-8 dB. With the timing known, tracking the carrier's phase across a whole transmission instead of one mark at a time is worth about 3 dB more in simulation. Deep fades on a carrier that is only +2 dB at its peak still do not copy.
