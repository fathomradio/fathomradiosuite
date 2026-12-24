# Roadmap

The suite waves sequence integration work. Decoder and radio improvements can proceed independently.

## Where things stand

On 2026-12-24.

- **To build:** copy through very deep and very slow fades, and stations on nearly the same frequency ([#124](https://github.com/fathomradio/fathomcw/issues/124)). Following a beacon (C005). A band scope view. A second receiver on the sound card or `rtl_tcp`.
- **Waits for a published description:** remote web receivers.
- **On hold:** SoapySDR, because the Boost license is not allowed.
- **Needs equipment:** [#125](https://github.com/fathomradio/fathomcw/issues/125).

## Map, replay and CW operation

Track the [cw reception acceptance checklist](operating-coverage.md) alongside these milestones. It expands the existing work into 5 independently reviewable requirements. [Suite tracking](https://github.com/fathomradio/fathom/issues/46) records cross-app results.

Follow [the implementation issue](https://github.com/fathomradio/fathomcw/issues/144), [FathomMap](https://github.com/fathomradio/fathom/issues/27) and the [suite integration plan](https://github.com/fathomradio/fathom/issues/26). These features are built and tested with recordings, simulators and pretend radios. Real receivers and the Pi 5 are left, in [#46](https://github.com/fathomradio/fathom/issues/46) and [#7](https://github.com/fathomradio/fathom/issues/7).

1. **Follow a signal.** Keep improving weak-signal copy, carrier tracking through drift and fading, and separation during pileups. Consume shared SDR streams from the selected receiver. Retain standalone audio and recording input.
2. **Review a missed call.** Let the operator select a recent interval in the shared rolling audio or I/Q buffer and re-decode it with another filter while the live waterfall continues. Preserve the original UTC, dial, sideband and frequency calibration through retunes. Clearly mark replay. Exclude it from live spotting, reports and keying. Copy again does this in the browser for audio captured on this computer. A listener's page does the same with the audio the server keeps. Another filter for one signal and Pi 5 measurements remain.
3. **Connect to Logger.** Show confirmed spots with known locations on FathomMap. Done in FathomLogger's map, which places a spot by its own grid or by the grid from an earlier contact. Leave unlocated calls selectable in the list. Display worked and needed status supplied by [Logger](https://github.com/fathomradio/fathomlogger/issues/19). Open a draft on request, keeping tuning and saving separate (done: Send to Logger). With Logger closed, preserve standalone copying and local spots.
4. **Practice before keying.** Offer adjustable speed, fading, interference and contest practice in the shared simulator. Keep Morse generation and scoring in CW. Add separately armed keyboard and memory keying through the station owner with a local stop and lease expiry. Practice cannot address real radios or production logs.

**Acceptance.** Recover a missed call across a retune while another carrier remains live. Verify one live spot, no replay duplicates and one operator-confirmed contact. Compare CPU, memory and dropped samples on Pi 5 with replay enabled and disabled. During simulated keying, disconnect the client and verify release with no automatic restart.

## Suite milestones

The [suite roadmap](https://github.com/fathomradio/fathom/blob/main/docs/roadmap.md) sets the integration order. Waves 4 and 6 are finished. Each wave links to its acceptance checklist.

Track [foundation adoption](https://github.com/fathomradio/fathomcw/issues/114) and keep the decoder and radio plans below.

| Wave | FathomCW deliverable |
| --- | --- |
| [4 · Adopt the shared foundation across all four apps](https://github.com/fathomradio/fathom/issues/10) | Compare local and shared waterfall behavior. Promote missing features upstream before migration. Keep decoding and keying here. |
| [5 · Validate station ownership, passive receive and Pi 5 performance](https://github.com/fathomradio/fathom/issues/7) | Check FT DX10 band changes, live copy, false spots, GPU fallback, telnet clients and Pi CPU cost. |
| [6 · Unify station configuration, discovery and diagnostics](https://github.com/fathomradio/fathom/issues/11) | Select a station profile and display the active receiver, clock quality and stale CAT state. |
| [7 · Make multi-operator logging durable across computers](https://github.com/fathomradio/fathom/issues/12) | Send explicitly confirmed contacts with stable IDs and station context. Never turn a decoded spot into a logged QSO automatically. |
| [8 · Deliver POTA Field Mode and disaster recovery](https://github.com/fathomradio/fathom/issues/13) | Support passive park monitoring without internet. Expire old spots and retain local decoder operation. |
| [9 · Coordinate voice, contests and multiple transmitters](https://github.com/fathomradio/fathom/issues/14) | Respect transmit leases and band interlocks for CW contest messages. Stop keying on revoked ownership. |
| [10 · Ship remote access, mobile operation and unified releases](https://github.com/fathomradio/fathom/issues/15) | Expose receive status to authorized clients and test headless Pi installation and rollback. |

### Field and remote access

Follow the [suite gateway plan](https://github.com/fathomradio/fathom/blob/main/docs/roadmap.md#field-networks-and-remote-stations). Field events use a local network without internet or VPN. Remote operators supply their own private network, such as NetBird or Tailscale. Require explicit device and user permissions in both modes.

Offer authorized read-only CW spots, waterfall and receive audio through the gateway. Keep decoding and key timing at the station. A listener's page may send CW only from a device paired with a one-time code that the operator allowed to send, and only while sending is armed on that page. A device that joined with the shared password never sends. Built as `fathom serve --pair` and `fathom devices` ([#171](https://github.com/fathomradio/fathomcw/issues/171)), with its own TLS address and no shared password; a first try into a dummy load is open. Test loss of the remote session during a simulated message. Stop remote keying locally and never resume the message on reconnect.

## Decoder

- **Very slow sending.** Long files are decoded in overlapping 90 second slices, joined where both copies pause. What remains at 5 WPM overall is a first word that is trimmed away when none of its letters has three elements.
- **Weak signals.** Copy currently becomes unreliable between -6 and -8 dB SNR in 500 Hz. Tracking the carrier phase across a whole transmission, rather than one mark at a time, is expected to gain roughly 3 dB.
- **Deep fades.** Improve copy of a carrier that is only slightly above the noise at the peak of a deep fade.
- **Pileup separation.** Separate stations that send at the same moment on nearly the same frequency.

## Inputs and radios

- SoapySDR support is on hold, because the Boost license is not allowed (2026-12-24). `rtl_tcp` covers up to 192 kHz with `--rtl-width`; a check with a real dongle is open.
- A second receiver on the sound card or `rtl_tcp`. I/Q streams already cover several.

## Releases

- Signed and notarized desktop builds.
- Published release packages for macOS, Windows, and Linux.

## Feature-gap audit follow-ups

Refs fathomradio/fathom#64

- **I/Q balance** ([#167](https://github.com/fathomradio/fathomcw/issues/167)). Estimate and correct gain and phase imbalance in quadrature I/Q input, so mirror images of strong signals are reduced before the display and decoder. The corrector is in `fathom-core` as `IqBalancer`: blind gain and phase estimation with an image-rejection readout, limited to ±3 dB and ±10°, about 0.03% of a core at 192 kHz. It is wired into the live decoder (`Monitor`), the waterfall (`DisplayFft`) and the browser decoder's bindings, off by default, with `set_iq_balance` to turn it on and the measured image rejection for diagnostics; `balance_recording` corrects a whole recording before analysis. Settings has the switch, for live input, I/Q recordings and a listener's `rtl_tcp` input (`--iq-balance`), and Diagnostics shows the measured rejection. A check on real receiver hardware is still open.
- **Network SDR inputs and several bands** ([#168](https://github.com/fathomradio/fathomcw/issues/168)). `fathom serve --iq-stream` reads I/Q from FathomSDR, or any program that serves Fathom's receive streams on this computer. It can be repeated for up to eight bands, each a whole stream or a slice of one, with all spots on one telnet port. A simulated pair of radios covers a retune, a reconnect and overlapping slices. It also reads I/Q straight from a radio that speaks TCI, and can show confirmed spots on that radio's display. Still open: remote web receivers, a real TCI radio, and CPU and memory for each band on a Raspberry Pi 5.
- **CW learning practice and sending controls** ([#169](https://github.com/fathomradio/fathomcw/issues/169)). The sending controls are in `fathom-core` as `Sender`: transmit speed with a default to return to, Farnsworth timing, typed prosigns in angle brackets, pause at a character boundary and an immediate abort that clears the queue. The `fathomcw-keyer` crate plays it as a keyed tone under the station owner's lease, and `fathom send` runs it: unarmed at the start, one key-down for each message, a local stop, and typed text plus the message requests of station API 1.7 ([#171](https://github.com/fathomradio/fathomcw/issues/171)). It is tested on a simulated station only, as is sending from a paired listener page. The decoders and the skimmer do not depend on it. Learning practice is in `fathom-core` (`learn` and `key`) and on the command line as `fathom practice`: a character course, groups, words, made-up calls, contest exchanges and numbered messages, separate character and overall speeds, WAV lessons, and scores by character with confusions. The Practice page in the web UI plays and scores the same lessons, and has an on-screen straight key and iambic paddles (modes A and B). The desktop app has a Send CW panel over the same keyer, with saved texts, speed and a stop key. Still open: a first try on a radio into a dummy load, and whether a listener's web page should be able to send at all.

### Low priority display items

- A band scope view.

Built: marks for QRL? and reports beside a call, its newest copy when you point at it, **Darken key clicks** for the waterfall, a view of how evenly a station is keyed (under Copy again), and the listener's spectrum over UDP.
