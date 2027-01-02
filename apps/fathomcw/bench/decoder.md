# Decoder benchmark

Results from `cargo run --release -p fathom-server -- bench`, `--practice`, and `--cpu`. Re-run them after any decoder change and compare against this page.

- **CER** (character error rate) ignores spaces. A missed synthetic station counts as a CER of 100% and a missed call.
- **Word accuracy** counts a missing or extra word as an error.
- **SNR** is measured in a 500 Hz bandwidth. The generator's noise is full-band, and the bench converts.

## Streaming monitor at 8 kHz

Run `cargo test --release -p fathom-core --lib live_monitor_accuracy -- --ignored --nocapture` to exercise the audio monitor with 100 ms blocks. Each case uses four seeds and 14 seconds of audio per seed, long enough for the whole message and a pause after it. The signal is a 750 Hz carrier sending a fictional call at 26 WPM. Each run is scored on the last copy within 25 Hz of that carrier, against the whole message with spaces ignored. A missing copy counts as the whole message wrong. Set `FATHOM_BENCH_COPY=1` to print each copy.

| Case | SNR in 500 Hz | CER |
| --- | ---: | ---: |
| Machine | 18 dB | 0.00% |
| Straight key | 3 dB | 0.00% |
| Straight key | 10 dB | 0.00% |
| Straight key | 20 dB | 0.00% |
| Straight key, letters and words at 0.6 of their spacing | 10 dB | 7.35% |
| Straight key, letters and words at 0.6 of their spacing | 20 dB | 1.47% |
| Machine with 0.6 Hz fading at 75% depth | 10 dB | 1.47% |
| Machine with 0.6 Hz fading at 95% depth | 10 dB | 42.65% |
| Machine with eight static crashes per second | 10 dB | 0.00% |

The straight key uses the generator's variable spacing model, and `Station::spacing` scales its letter and word gaps. Where the letter gaps are compressed, the reader splits element, letter and word gaps from the sender's own gaps instead of fixed multiples of the dit. Before that, the 0.6 spacing cases measured 17.65% and 20.59%, and 4 of 12 seeds copied the call in one batch read against 7 now. Splitting at a clear hole between the lengths, see below, moved them from 4.41% and 5.88% to the values here: two letters worse at 10 dB, three better at 20 dB. At 95% fading depth the carrier spends about a quarter of each cycle more than 14 dB down, and the letters sent then are mostly lost. Wall time divided by audio duration measures throughput, about 2 to 5% of one core here. Measure process CPU separately on the target hardware.

### Wider streaming sweep

Run `cargo test --release -p fathom-core --lib live_monitor_wide -- --ignored --nocapture` for a broader version: six calls at 24 to 29 WPM, each with the fade starting at two phases, and 16 s of audio, so several seconds of noise follow each message. One letter is under 1% of a row, so it is the better guide when tuning. The same `FATHOM_BENCH_COPY=1` prints each copy. `FATHOM_BENCH_SHIFT` with any number gives other noise, speeds and fades, to check that a change is not fitted to these.

| Case | SNR in 500 Hz | CER |
| --- | ---: | ---: |
| Machine, 0.3 Hz fading at 75% depth | 10 dB | 7.5% |
| Machine, 0.6 Hz fading at 75% depth | 10 dB | 1.5% |
| Machine, 1.0 Hz fading at 75% depth | 10 dB | 1.0% |
| Machine, 0.6 Hz fading at 90% depth | 10 dB | 20.0% |
| Straight key, 0.6 Hz fading at 75% depth | 10 dB | 3.5% |
| Machine, 0.5 Hz fading at 60% depth | 6 dB | 4.5% |
| Straight key at 0.6 of its spacing | 15 dB | 2.5% |
| Straight key at 0.7 of its spacing | 8 dB | 1.5% |
| Straight key | 3 dB | 0.5% |
| Machine | 0 dB | 0.5% |
| **All** | | **4.30%** |

When several bandwidth looks read the same call, a look whose whole copy another look spells letter for letter gets a small tiebreak bonus (at most 10 points, from the most confident matching look only). Before that tiebreak the sweep measured 18.50% overall, and 14.5% on the 0 dB row.

An uneven hand can stretch one gap in ten well past the others of its kind. Where the sorted lengths have one clear hole between them, dits and dahs, element gaps and letter gaps, and letter gaps and word gaps are now split there, not at a fixed multiple of the dit. The whole sweep:

| `FATHOM_BENCH_SHIFT` | Before | Now |
| --- | ---: | ---: |
| 0 | 8.85% | 8.00% |
| 303 | 10.15% | 9.85% |
| 611 | 8.85% | 8.60% |

Over 100 other messages from a straight key, errors fell from 3.9% to 1.0% at 8 dB and from 5.2% to 1.7% at 25 dB.

On a fading signal the letter reader below is tried too, and its copy is preferred. When it was added, the whole sweep before and after, with three shifts (the choices were made on the first one):

| `FATHOM_BENCH_SHIFT` | Before | Now |
| --- | ---: | ---: |
| 0 | 16.95% | 8.85% |
| 303 | 15.85% | 10.15% |
| 611 | 15.95% | 8.85% |

Earlier, a reading was also scored on how well its keying fits the received level, not only on what it spells. It counts only while the signal fades: applied to every signal, it made the 0 dB row worse. That step alone:

| `FATHOM_BENCH_SHIFT` | Before | After |
| --- | ---: | ---: |
| 0, the table above | 17.65% | 16.95% |
| 303 | 17.25% | 15.85% |
| 611 | 17.05% | 15.95% |

Two milder rows, 0.3 Hz at 10 dB and 0.5 Hz at 6 dB, lost up to 2 points in the table above. The deepest fade gained 9.5.

The letter reader then learned two more things about a fading signal. It takes its speed from the letters it has read, because the best score was usually at a speed 8 to 17% too fast. And it looks for a call that was sent twice by the keying itself, not by the letters. The whole sweep before and after, with four shifts (the choices were made on other made-up signals):

| `FATHOM_BENCH_SHIFT` | Before | After | 90% depth before | 90% depth after |
| --- | ---: | ---: | ---: | ---: |
| 0 | 8.00% | 6.50% | 33.5% | 27.5% |
| 303 | 9.85% | 8.55% | 36.5% | 34.0% |
| 611 | 8.60% | 7.80% | 34.5% | 29.5% |
| 1207 | 4.95% | 4.25% | 23.5% | 19.0% |

The rows without fading did not change. Single fading rows moved by up to half a point the other way.

How much more is possible? With 24 calls sent twice at 10 dB, the reader was given the true level of the signal at every moment. At 0.6 Hz and 90% depth that alone changed the errors from 31.8% to 30.8%: what is lost in the trough is lost in the noise. Only the second sending can tell, since the fade hits other letters. With both sendings put at their true places the call was right in 16 of 24, against 4 for one of them alone. The reader showed it in 8 before and in 13 now. At 95% depth it was 10 with the true places, and 0 before against 3 now.

### Following the carrier's phase

A steady carrier has the same phase in every mark. The letter reader now learns it from the marks around each one, about a second either way, and a mark must agree with it. It does so only where the phase holds. Their agreement, from 0 to 1, is over 0.9 for a steady carrier down to -6 dB and under 0.2 for what is read in noise, and 0.85 is asked for. A carrier that drifts by a hertz or more in 12 seconds is mostly read as before.

The whole sweep, before and after:

| `FATHOM_BENCH_SHIFT` | Before | Now | 90% depth before | 90% depth now |
| --- | ---: | ---: | ---: | ---: |
| 0, the table above | 6.50% | 4.30% | 27.5% | 20.0% |
| 303 | 8.55% | 5.55% | 34.0% | 20.0% |
| 611 | 7.80% | 5.35% | 29.5% | 20.0% |
| 1207 | 4.25% | 4.15% | 19.0% | 20.5% |

Single rows lost up to 3 points at one shift, such as 0 dB at the last one. Near the noise the synthetic scenarios below now have 80 runs a row, since what is copied there depends on the noise more than on the decoder:

| Scenario | Errors before | Errors now | Calls copied before | Calls copied now |
| --- | ---: | ---: | ---: | ---: |
| weak-2 | 14% | 7% | 72% | 82% |
| weak-4 | 30% | 18% | 40% | 65% |
| weak-4-twice | 22% | 13% | 72% | 95% |
| weak-6 | 70% | 45% | 11% | 19% |
| weak-6-twice | 69% | 57% | 34% | 42% |
| weak-6-master | 69% | 43% | 25% | 38% |

### Slow fades

A fade that takes longer than a call used to be read like a steady signal, because the level could be followed and no single mark looked weak. The letter reader's copy was then not used in the trough. Now a level that stays under half for 500 ms or more between two loud parts counts as a fade. `live_monitor_slow_fades` sends each of four calls 12 times over a minute at +10 dB, starting at two points of the fade:

| Fade | Depth | Errors before | Errors now |
| --- | ---: | ---: | ---: |
| none | | 0.3% | 0.3% |
| 0.03 Hz | 75% | 3.1% | 3.1% |
| 0.06 Hz | 75% | 7.0% | 3.7% |
| 0.12 Hz | 75% | 9.7% | 2.4% |
| 0.03 Hz | 90% | 12.4% | 12.4% |
| 0.06 Hz | 90% | 25.1% | 15.7% |
| 0.12 Hz | 90% | 28.6% | 17.8% |

At 90% depth the trough lies at -10 dB, and the signal is under -4 dB for about a fifth of the time, so most of what is left cannot be read. The 500 ms were chosen on the sweep above with shifts 0, 303 and 611, which went from 4.30, 5.55 and 5.35% to 4.00, 4.90 and 4.45%. Shift 1207 was only looked at afterwards and went from 4.15 to 3.85%. The `qsb` row below went from 8 to 5% errors and from 94 to 100% of the calls.

### Two stations on nearly the same frequency

No filter parts two stations 15 Hz apart. But once the louder one is read, its marks are known, and a steady carrier keeps its phase from mark to mark. Its level and phase are averaged over about a second, where the other station cancels out, and it is taken away. What is left within 70 Hz is read like any other audio. When a second station is found, each is taken away once more to read the other. `two_stations_close_together` has eight pairs a row, the weaker one at 9 dB, both sending at the same time:

| Apart | Louder by | Weaker one read before | Now | Louder one read before | Now |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 10 Hz | 0 dB | 0 of 8 | 1 of 8 | 0 of 8 | 3 of 8 |
| 10 Hz | 6 dB | 0 of 8 | 7 of 8 | 5 of 8 | 7 of 8 |
| 10 Hz | 12 dB | 0 of 8 | 8 of 8 | 8 of 8 | 8 of 8 |
| 15 Hz | 0 dB | 0 of 8 | 6 of 8 | 0 of 8 | 4 of 8 |
| 15 Hz | 6 dB | 0 of 8 | 7 of 8 | 7 of 8 | 8 of 8 |
| 15 Hz | 12 dB | 0 of 8 | 8 of 8 | 8 of 8 | 8 of 8 |
| 20 Hz | 0 dB | 1 of 8 | 8 of 8 | 3 of 8 | 8 of 8 |
| 30 Hz | 6 dB | 1 of 8 | 8 of 8 | 8 of 8 | 8 of 8 |
| 60 Hz | 12 dB | 0 of 8 | 8 of 8 | 8 of 8 | 8 of 8 |

All other rows from 20 to 60 Hz are 8 of 8 for both as well. In these 144 pairs, 2 wrong calls came out, against 3 before. A station found this way must sign a call of its own that no other look contradicts, and must not key in step with the louder one. After that it is followed for 30 seconds without signing again. Both are spotted when each signs twice and the calls differ in three letters or more.

It needs a carrier that holds its phase. Two paths that fade differently, a drifting transmitter, and stations of equal strength 10 Hz apart are not solved. All signals are made up.

Knowing the true phase and speed beforehand was worth about 1.5 dB with made-up signals, and the learned phase comes close to that. Phase alone does not reach -8 dB.

## Code-practice recordings

Public code-practice recordings at their native sample rate (8 kHz MP3, tone at 750 Hz), decoded the way every recording is: in overlapping 45 second slices that share 10 seconds and are joined where both copies pause. Speeds of 15 WPM and below use Farnsworth timing with 15 WPM characters; 18 WPM and above use standard timing. `scripts/fetch-practice.sh` downloads the set listed in `bench/practice/manifest.json`. All 13 files, two hours and 40 minutes, take about five minutes on a 4-core machine.

| File | Speed | Timing | CER | Word accuracy | Speed heard |
| --- | ---: | --- | ---: | ---: | ---: |
| 2026-03-04-05 | 5 | Farnsworth | 1% | 98% | 15 WPM |
| 2026-03-04-7.5 | 7.5 | Farnsworth | 0% | 99% | 15 WPM |
| 2026-03-04-10 | 10 | Farnsworth | 0% | 99% | 15 WPM |
| 2026-03-04-13 | 13 | Farnsworth | 1% | 98% | 15 WPM |
| 2026-03-04-15 | 15 | Farnsworth | 0% | 100% | 15 WPM |
| 2026-03-04-18 | 18 | standard | 0% | 100% | 18 WPM |
| 2026-03-03-20 | 20 | standard | 0% | 99% | 20 WPM |
| 2026-03-03-25 | 25 | standard | 0% | 99% | 25 WPM |
| 2026-03-03-30 | 30 | standard | 0% | 100% | 30 WPM |
| 2026-03-03-35 | 35 | standard | 0% | 100% | 35 WPM |
| 2026-03-03-40 | 40 | standard | 0% | 100% | 40 WPM |
| 2026-01-07-05 | 5 | Farnsworth | 2% | 97% | 15 WPM |
| 2026-01-06-20 | 20 | standard | 0% | 99% | 20 WPM |

What slices this short need from the decoder:

- **A cut character.** A slice, like the live decoder's window, mostly starts and stops inside a character. The piece that is left spells nothing, and one such piece at the edge used to send a perfect copy to the readers for weak signals. Those read a clear 13 WPM station as `TTE GATT RUM` for `THE GAME RUM`. The piece is left out now.
- **Silence between the elements.** Compressed audio has noise only while the key is down. A carrier that stands 20 dB over its neighbours is no longer measured against that noise. Before, 45 seconds at 5 WPM often showed no station at all.
- **Signs of plain text.** The letter reader knows the full stop, comma, `=` and `+` on a clear signal. Before, they came out as `AK`, `0`, `Y` and `AR`. Near the noise it still looks only for what calls are made of.
- **Word gaps.** When most looks at a steady signal are sure of the same copy, the letter reader, which holds gaps to three and seven dits, is not asked.

On 275 seconds of a busy 80 m contest band, recorded off the air and cut into five 3 kHz parts, 45 second slices confirm 27 calls in about one minute. Read as one piece, the same parts took several times longer and listed about 19. Slices of 12 to 90 seconds confirmed 23 to 25.

## Missing audio

Audio can be lost, and the decoder hears nothing while the operator transmits or retunes. Joined around the hole, the rest of a call spells another one, such as `K1A` for `K1ABC`. With 0.3 or 1 second cut out of a CQ at 84 different moments, the live decoder listed 17 wrong calls. It now leaves out a call that has a hole in it or right beside it, and in 52 tries listed one.

## Synthetic scenarios

One station per run unless stated. Each row is run once per call for four calls (`W1AMXY`, `K8AXLR`, `K1ABC`, `N7AMQX`; the pileup rotates six calls through its six slots) and reports the mean, so a score does not hang on how one call's letters sound. **CER range** is the best and worst single run. A spot needs the call after `DE`, `CQ`, or `TEST`. **False spots** and **Busted spots** count what would go out live: spots the copy ledger confirms (two copies of a call, or one of a call in the prior list; a one-by-one call such as `K1A` needs one more). **False before confirming** counts every spot the decoder emitted.

| Scenario | What it is | CER | CER range | Call copy | False spots | Busted spots | False before confirming | Time to first spot |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| clean | +18 dB, 22 WPM machine | 0% | 0–0% | 100% | 0% | 0% | 0% | 6.92 s |
| weak-0 | 0 dB in 500 Hz | 0% | 0–0% | 100% | 0% | 0% | 0% | 6.93 s |
| weak-8 | -8 dB in 500 Hz | 100% | 100–100% | 0% | 0% | 0% | 0% | — |
| weak-15 | -15 dB in 500 Hz | 100% | 100–100% | 0% | 0% | 0% | 0% | — |
| speed-10 | 10 WPM, +8 dB | 0% | 0–0% | 100% | 0% | 0% | 0% | 10.82 s |
| speed-50 | 50 WPM, +8 dB | 0% | 0–0% | 100% | 0% | 0% | 0% | 3.19 s |
| hand | straight key, 16 WPM, +8 dB; 4 calls x 4 hands | 0% | 0–0% | 100% | 0% | 0% | 0% | 10.26 s |
| qsb | 0.4 Hz fade, depth 0.75, +8 dB; 4 calls x 4 fade phases | 5% | 0–18% | 100% | 0% | 0% | 0% | 7.46 s |
| qrn | +10 dB plus 8 static crashes/s | 0% | 0–0% | 100% | 0% | 0% | 0% | 8.40 s |
| qrm-70 | two calls 70 Hz apart, +6 dB | 8% | 6–12% | 100% | 0% | 0% | 0% | 7.23 s |
| chirp | 45 Hz drift and key clicks, +8 dB | 0% | 0–0% | 100% | 0% | 0% | 0% | 5.89 s |
| pileup | six contest exchanges, -4 to +10 dB | 6% | 5–7% | 83% | 0% | 0% | 10% | 7.04 s |
| weak-2 | -2 dB, the call once; 4 calls x 20 noises | 7% | 0–20% | 82% | 0% | 0% | 4% | 6.93 s |
| weak-4 | -4 dB, the call once; 80 runs | 18% | 0–40% | 65% | 0% | 0% | 0% | 6.94 s |
| weak-4-twice | -4 dB, the call twice; 80 runs | 13% | 0–35% | 95% | 0% | 0% | 14% | 8.51 s |
| weak-6 | -6 dB, the call once; 80 runs | 45% | 9–100% | 19% | 0% | 0% | 0% | 6.79 s |
| weak-6-twice | -6 dB, the call twice; 80 runs | 57% | 0–100% | 42% | 0% | 0% | 0% | 8.74 s |
| weak-6-master | -6 dB, the call once and in the prior; 80 runs | 43% | 9–100% | 38% | 0% | 0% | 0% | 6.88 s |
| ghosts | one carrier plus nine key-click images | 39% | 33–41% | 100% | 0% | 0% | 0% | 7.55 s |

The **qsb** row is four calls, each sent twice, at four points in the fade cycle (16 runs), so it does not hang on where one call's letters fall in the fade. The troughs sit near -4 dB in 500 Hz, where most of the remaining errors are elements broken by noise. A one-by-one call that a fade carves out of a longer call earns no agreement between looks and needs an extra copy before it is spotted.

With a call sent twice, nearly all are copied at -4 dB and about four in ten at -6 dB. Sent once at -8 dB, none are. The live spot ledger also needs two independent copies before a call is published.

The `hand` row used to show 16% CER and 25% of the calls. Its clip of 10 seconds ended before the message did, so most of that was missing audio. The row now has 14 seconds and four hands for each call. Measured that way, the decoder before the split at a clear hole had 5% CER (0–36%) and 88% of the calls. The same change raised the pileup's false spots before confirming from 13% to 17%. None of them went live.

## How the decoder reads a carrier

- **Matched filtering.** Each carrier's envelope is a boxcar average over the dit length, which is the matched filter for a keyed carrier. Several bandwidths are tried, and agreement between them adds to a reading's score.
- **Timing.** A semi-Markov segment reader finds the elements and gaps. Long Farnsworth pauses are not mistaken for word spaces, and a lone dit between long pauses is kept.
- **Fades.** The slicing level follows a fade so a faded copy is still read at the right threshold. Several readings are made, and the one kept has to fit the level of the keying as well as spell something.
- **Letter reader.** When no two readings agree on a call, a coherent letter reader keeps the complex baseband, scores each mark by the phasor summed over the whole mark, and reads whole letters over the Morse tree. Where the carrier's phase holds from mark to mark, a mark must agree with it, and near the noise that copy is then preferred.
- **Receiver noise.** Real noise swells and sinks, and the letter reader took that for a fade and was sure of what it read there. Its copy now counts only when the carrier's phase holds from mark to mark, or when another reading has some of the same letters at the same moments. Otherwise the row needs two readings through clearly different filter widths that agree, or a call, and that call is shown but not spotted. On 60 clips of 30 seconds from real receivers, 343 rows became 175. The synthetic table above did not change: its noise is steady, so it never showed this.
- **Fading signals.** The other readings slice an envelope, lose the same letters in a fade and agree with each other. A signal is taken to fade when letting single marks be weaker than the level near them explains it clearly better, and the copy is not just a run of dits. The letter reader's copy is then preferred even where the others agree on a call. A station's level always comes from the envelope, whichever copy is shown.
- **A call sent twice in a deep fade.** The two copies break in different places and no longer spell alike. The reader looks for keying that comes again after a word gap, reads both sendings as one, and keeps the result only when it is a plausible call that fills the time between them and neither sending clearly keys something else. It is one copy, so it does not confirm itself for a spot.
- **Spot rules.** A call is spotted only when it follows `DE`, `CQ`, or `TEST`. A reading whose call came from one look while another look copied a different call is shown but not spotted.

## Loud neighbours and key clicks

A loud, hard-keyed carrier spreads clicks across the passband and can hide or imitate weak stations near it.

- **Noise between overs.** In a station's pauses receiver noise reads as dits. A word of dits, or a lone letter other than K, is left out when it is 9 dB below the station's letters with dahs and 4 dB below the longer words on both sides of it, so a fading station keeps its own. On 90 seconds of two busy contest recordings, heard live, 202 words made only of dits became 68 and the same calls were found.
- **Overloaded receivers.** A row at least 25 dB below a loud carrier is dropped when it sounds with that carrier and not in its pauses. The same holds for a row where two loud carriers mix, which sounds only while both send. Another station also keys in those pauses, so it stays.
- **Key-click images.** A carrier tracker keeps the real tone and drops its click images. In the `ghosts` row (one carrier plus nine quieter images) the result is one channel, the call is copied, and there is no false spot. The text keeps some errors (about 40% CER) because the images remain in the audio.
- **Weak stations beside a loud one.** In a test of a 30 to 50 dB station with weaker CQs 150 to 520 Hz away (24 runs, 45 weaker stations, 48 kHz), 32 of 45 neighbours are spotted with no wrong spots.
  - A clear carrier (four times the band's noise between the loud station's elements) is lifted to the loudest carrier's level before slicing. Noise is not lifted.
  - Beside a carrier 12 dB or more louder within 1.2 kHz, each look adds a second moving average half as long, holding the loud carrier near -50 dB instead of about -30 dB.
  - A copy keyed letter for letter in step with a louder neighbour is treated as that neighbour's echo.
  - A copy that spells one call three different ways spots none of them.

## CPU

Release build, `bench --cpu`: 1.5 seconds of a 192 kHz passband with 16 stations from 800 Hz to 45% of the sample rate, +12 dB in 500 Hz. On a 4-core development machine this found 5 channels in 0.22 to 0.25 s (about 6.4x realtime), with each carrier read on its own core. Results depend on the host; measure on the target hardware. The letter reader adds about 15% on a band full of weak stations; a strongly copied station runs it only to tell whether it fades. `bench --cpu` measured 0.200 s with that step and 0.234 s without, which is within the spread between runs; the 8 kHz monitor above took 2.4 to 4.9% of real time against 2.0 to 5.7%. Raspberry Pi 5: not tested.

### Looking beneath a station

`live_load` feeds 30 seconds at 8 kHz to the live decoder on the 4-core development machine. With eight stations far apart, looking beneath each of them raised the load from about 0.13 to 0.16. With four pairs 18 Hz apart, it went from 0.13 with one station of each pair read to about 0.4 with all eight. Raspberry Pi 5: not tested.

### Live load on a wide passband

The live decoder rescans the last 12 seconds once a second, so its load is the share of each second spent decoding (1.0 is one decoder thread's worth, and above 1.0 it falls behind). Measured on 30 seconds of synthetic 8 kHz audio through a 300-3300 Hz receiver filter, fed in 100 ms blocks with the waterfall off and a 3 dB squelch, on a 4-core x86 development machine. Static crashes are 4 per second with a decaying tail, followed by a receiver AGC (2 ms attack, 300 ms release). The FSK case is eight 8-tone signals spaced 6.25 Hz with 160 ms symbols. The busy band is eight CW stations at +2 to +8 dB.

| Audio | Workers | Load before | Channels before | Load now | Channels now |
| --- | ---: | ---: | ---: | ---: | ---: |
| Band noise only | 1 | 0.014 | 0.1 | 0.015 | 0.0 |
| Static crashes and AGC | 1 | 1.12 | 14.7 | 0.014 | 0.0 |
| Static crashes and AGC | 3 | 0.40 | 14.7 | 0.010 | 0.0 |
| FSK signals | 1 | 0.85 | 12.8 | 0.026 | 0.0 |
| FSK signals | 3 | 0.30 | 12.8 | 0.015 | 0.0 |
| Two CW stations in crashes and AGC | 1 | 1.09 | 13.5 | 0.097 | 1.4 |
| Two CW stations among FSK signals | 1 | 0.82 | 12.9 | 0.083 | 1.5 |
| Eight CW stations | 1 | 0.17 | 5.3 | 0.17 | 5.2 |
| Eight CW stations | 3 | 0.093 | 5.3 | 0.090 | 5.2 |

"Before" is the decoder without the crash, AGC and FSK checks and with the squelch applied only after decoding. The CW stations are copied the same in both. On a slower single-board computer, scale the load by how much slower one of its cores is than the machine you compare with: at two to three times slower, one worker keeps up with all of the cases above.

