# Roadmap

The suite roadmap orders the work between apps. Decoder and radio improvements can proceed independently.

## Where things stand

On 2027-01-01.

- **Built:** every goal of [CW intelligence](https://github.com/fathomradio/fathomcw/issues/233), and FathomCW's part of [scanning](https://github.com/fathomradio/fathom/issues/229), the [waterfall](https://github.com/fathomradio/fathom/issues/230), [remote operation](https://github.com/fathomradio/fathom/issues/231) and [contests](https://github.com/fathomradio/fathomlogger/issues/214). The [index of the goals](https://github.com/fathomradio/fathom/issues/227) has what is left in the suite.
- **To build:** nothing that is listed here.
- **Built, not yet tried on real receivers:** Airspy, HackRF, SDRplay and others through SoapySDR ([#263](https://github.com/fathomradio/fathomcw/issues/263)), in a build with the feature `soapy`, and a KiwiSDR over the network ([#272](https://github.com/fathomradio/fathomcw/issues/272)). The code that reads them is in the foundation, shared with FathomSDR.
- **Needs equipment:** [#125](https://github.com/fathomradio/fathomcw/issues/125).

## Map, replay and CW operation

Track the [cw reception acceptance checklist](operating-coverage.md) alongside these milestones. It expands the existing work into 5 independently reviewable requirements. The [suite index](https://github.com/fathomradio/fathom/issues/26) says where the open work of every app is.

History: [the implementation issue](https://github.com/fathomradio/fathomcw/issues/144), closed, [FathomMap](https://github.com/fathomradio/fathom/issues/27) and the [suite integration plan](https://github.com/fathomradio/fathom/issues/26). These features are built and tested with recordings, simulators and pretend radios. Real receivers and the Pi 5 are left, in [#125](https://github.com/fathomradio/fathomcw/issues/125) and [#7](https://github.com/fathomradio/fathom/issues/7).

1. **Follow a signal.** Keep improving weak-signal copy, carrier tracking through drift and fading, and separation during pileups. Consume shared SDR streams from the selected receiver. Retain standalone audio and recording input.
2. **Review a missed call.** Let the operator select a recent interval in the shared rolling audio or I/Q buffer and re-decode it with another filter while the live waterfall continues. Preserve the original UTC, dial, sideband and frequency calibration through retunes. Clearly mark replay. Exclude it from live spotting, reports and keying. Copy again does this in the browser for audio captured on this computer. A listener's page does the same with the audio the server keeps. It can open weaker signals, and copy one signal again through another filter. Pi 5 measurements remain.
3. **Connect to Logger.** Show confirmed spots with known locations on FathomMap. Done in FathomLogger's map, which places a spot by its own grid or by the grid from an earlier contact. Leave unlocated calls selectable in the list. Display worked and needed status supplied by [Logger](https://github.com/fathomradio/fathomlogger/issues/19). Open a draft on request, keeping tuning and saving separate (done: Send to Logger). With Logger closed, preserve standalone copying and local spots.
4. **Practice before keying.** Offer adjustable speed, fading, interference and contest practice in the shared simulator. Keep Morse generation and scoring in CW. Add separately armed keyboard and memory keying through the station owner with a local stop and lease expiry. Practice cannot address real radios or production logs.

**Acceptance.** Recover a missed call across a retune while another carrier remains live. Verify one live spot, no replay duplicates and one operator-confirmed contact. Compare CPU, memory and dropped samples on Pi 5 with replay enabled and disabled. During simulated keying, disconnect the client and verify release with no automatic restart.

## Suite

The [suite roadmap](https://github.com/fathomradio/fathom/blob/main/docs/roadmap.md) has the state of each area and links to its issue.

Track [foundation adoption](https://github.com/fathomradio/fathomcw/issues/114) and keep the decoder and radio plans below.

### Field and remote access

Follow the [suite gateway plan](https://github.com/fathomradio/fathom/blob/main/docs/roadmap.md#field-networks-and-remote-stations). Field events use a local network without internet or VPN. Remote operators supply their own private network, such as NetBird or Tailscale. Require explicit device and user permissions in both modes.

Offer authorized read-only CW spots, waterfall and receive audio through the gateway. Keep decoding and key timing at the station. A listener's page may send CW only from a device paired with a one-time code that the operator allowed to send, and only while sending is armed on that page. A device that joined with the shared password never sends. Built as `fathom serve --pair` and `fathom devices` ([#171](https://github.com/fathomradio/fathomcw/issues/171)), with its own TLS address and no shared password; a first try into a dummy load is open. Test loss of the remote session during a simulated message. Stop remote keying locally and never resume the message on reconnect.

## Decoder

- **Very slow sending.** Long files are decoded in overlapping 45 second slices, joined where both copies pause. What remains at 5 WPM overall is a first word that is trimmed away when none of its letters has three elements.
- **Weak signals.** A call sent twice is copied nearly always at -4 dB SNR in 500 Hz, about four times in ten at -6 dB. Sent once at -8 dB it is not copied. The carrier's phase is followed from mark to mark. What is left to gain is in more sendings of the same call. On public recordings of distant stations on 160, 80 and 40 m many copies still have wrong letters. Two that look clear on the waterfall were followed mark by mark: in one the dahs run together, in the other marks fade to the noise within a letter.
- **Deep fades.** About 20% errors remain at 90% depth. What is lost in the trough is below the noise, so only another sending can tell it. A fade that lasts longer than a call is followed through its trough, so at 75% depth 2 to 4% errors remain.
- **Pileup separation.** Done for made-up signals: a station 10 to 70 Hz from a louder one is read once the louder one is taken away. Two of equal strength closer than 20 Hz are only read some of the time. See [the measurements](../bench/decoder.md#two-stations-on-nearly-the-same-frequency).

## Inputs and radios

- SoapySDR receivers can be bands of a listener since [#263](https://github.com/fathomradio/fathomcw/issues/263). `rtl_tcp` covers up to 192 kHz with `--rtl-width`; a check with real receivers of both kinds is open.

## Releases

- Published release packages, unsigned on macOS and Windows, for macOS, Windows, and Linux.

## Feature-gap audit follow-ups

Refs fathomradio/fathom#64

- **I/Q balance** ([#167](https://github.com/fathomradio/fathomcw/issues/167)). Estimate and correct gain and phase imbalance in quadrature I/Q input, so mirror images of strong signals are reduced before the display and decoder. The corrector is in `fathom-core` as `IqBalancer`: blind gain and phase estimation with an image-rejection readout, limited to ±3 dB and ±10°, about 0.03% of a core at 192 kHz. It is wired into the live decoder (`Monitor`), the waterfall (`DisplayFft`) and the browser decoder's bindings, off by default, with `set_iq_balance` to turn it on and the measured image rejection for diagnostics; `balance_recording` corrects a whole recording before analysis. Settings has the switch, for live input, I/Q recordings and a listener's `rtl_tcp` input (`--iq-balance`), and Diagnostics shows the measured rejection. A check on real receiver hardware is still open.
- **Network SDR inputs and several bands** ([#168](https://github.com/fathomradio/fathomcw/issues/168)). `fathom serve --iq-stream` reads I/Q from FathomSDR, or any program that serves Fathom's receive streams on this computer. It can be repeated for up to eight bands, each a whole stream or a slice of one, with all spots on one telnet port. Dongles behind `rtl_tcp` can be bands too, and the page shows the band chosen under Show, up to 192 kHz with its stations' labels, which is what a band scope would show. A simulated pair of radios covers a retune, a reconnect and overlapping slices. It also reads I/Q straight from a radio that speaks TCI, and can show confirmed spots on that radio's display. Still open: remote web receivers, a real TCI radio, and CPU and memory for each band on a Raspberry Pi 5.
- **CW learning practice and sending controls** ([#169](https://github.com/fathomradio/fathomcw/issues/169)). The sending controls are in `fathom-core` as `Sender`: transmit speed with a default to return to, Farnsworth timing, typed prosigns in angle brackets, pause at a character boundary and an immediate abort that clears the queue. The `fathomcw-keyer` crate plays it as a keyed tone under the station owner's lease, and `fathom send` runs it: unarmed at the start, one key-down for each message, a local stop, and typed text plus the message requests of station API 1.7 ([#171](https://github.com/fathomradio/fathomcw/issues/171)). It is tested on a simulated station only, as is sending from a paired listener page. The decoders and the skimmer do not depend on it. Learning practice is in `fathom-core` (`learn` and `key`) and on the command line as `fathom practice`: a character course, groups, words, made-up calls, contest exchanges and numbered messages, separate character and overall speeds, WAV lessons, and scores by character with confusions. The Practice page in the web UI plays and scores the same lessons, and has an on-screen straight key and iambic paddles (modes A and B). The desktop app has a Send CW panel over the same keyer, with saved texts, speed and a stop key. Still open: a first try on a radio into a dummy load.

### Low priority display items

Built: marks for QRL? and reports beside a call, its newest copy when you point at it, **Darken key clicks** for the waterfall, a view of how evenly a station is keyed (under Decode again), and the listener's spectrum over UDP.
