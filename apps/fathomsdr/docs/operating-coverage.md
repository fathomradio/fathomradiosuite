# Receive workspace coverage

[Roadmap](roadmap.md) · [Suite index](https://github.com/fathomradio/fathom/issues/26) · [Related work](https://github.com/fathomradio/fathomsdr/issues/3)

Add input coverage in stage 2, demodulation and scans in stage 3, and routed audio and spectrum in stage 4. FathomSDR stays receive-only, including when a board can transmit. Supervised output belongs to the station owner.

These are acceptance requirements. Check a row only after all listed behaviors and its applicable compatibility cases in the suite tracker pass. Record a test, supported platforms and any remaining limits in the tracking issue. A simulation alone cannot establish live service or hardware support.

## Where the open rows stand

Sorted on 2026-12-31. The rows below have the details.

| State | Rows | Count |
| --- | --- | ---: |
| Done | none | 0 |
| Built, waits for a check with real equipment or services ([#31](https://github.com/fathomradio/fathomsdr/issues/31)) | R002, R003, R004, R005, R006, R008, R009, R010, R011, R012, R013, R007 | 12 |
| Waits for a document, data, a license or a decision | R001 | 1 |

**Waits for a document**

- R001: descriptions of raw tuner streams and network receivers.

## Radio inputs and control

- [ ] **R001** Connect network I/Q servers, receiver control endpoints and raw tuner streams. Configure source, host, port, device, rate and reconnect status and detect occupied or missing devices. Progress: I/Q comes in from a sound input chosen by name, at a rate it offers, with losses and an unplugged device told, or from `rtl_tcp` at a host and port, where a server in use or missing is told. Its centre can follow the dial of the station's radio. Open: a real radio (#31), network servers, and raw tuner streams, which wait for a published description.
- [ ] **R002** Support USB RTL receivers and both wideband and HF receiver families. Select devices by identity. Offer gain, frequency correction, direct sampling, guarded bias supply and platform driver guidance. Progress: live sources with gain, retuning, loss marking and removal, tested with made-up signals, and I/Q from a sound input. An RTL-SDR through `rtl_tcp` with gain steps, frequency correction, direct sampling, a bias supply that is off unless asked for, and driver guidance, tested with a made-up receiver. Airspy, HackRF, SDRplay and others work through SoapySDR, chosen by driver and serial number, with frequency correction, a choice of antenna and the same guarded bias supply. Open: a check with real ones ([#31](https://github.com/fathomradio/fathomsdr/issues/31)).
- [ ] **R003** Receive from network and USB transceiver boards. Show model, firmware, tuning limits, saved frequency, gain and automatic gain mode. Keep all transmit controls outside the receiver. Progress: a HackRF and other boards receive through SoapySDR, with their tuning limits, rates, gain and automatic gain. No call names the transmitting side. `inputs` shows a receiver's model, firmware, limits and gain, and where it was last used, and `--center last` goes there again ([#70](https://github.com/fathomradio/fathomsdr/issues/70)). Open: network receivers, and a check with a real board ([#31](https://github.com/fathomradio/fathomsdr/issues/31)).
- [ ] **R004** Expose named I/Q sources per VFO, distinguish true input bandwidth from selected audio span and route wideband data to scope, CW and Digital with discontinuity and overload indications. Progress: `serve` gives the capture to programs on this computer at its true rate, or one receiver's audio, with losses told to each. Each `serve` can have a name that the apps list. The app view marks where a recording was overloaded. `radios` serves several from one program, each under its name, and says when one is overloaded. FathomDigital's band scope and the page of a FathomCW listener show an overload of the stream they read. Open: a check with real receivers.
- [ ] **R005** Support device-specific span, tuning cursor, passband markings and interactive tuning while protecting receiver streams from expensive UI redraws. Progress: the app view shows a tuning cursor with its frequency and passband. The selected receiver is tuned by a click, by dragging it or by keys, and its width by dragging an edge. The cursor draws neither the waterfall nor the list, and a drag reaches the receiver once, when it ends. Open: the span of a live device.

## Listening, scanning and broadcast data

- [ ] **R006** Demodulate USB, LSB, AM, narrow FM and wide FM at a selected point in the capture. Support output selection, volume, squelch, frequency and bandwidth control and correctly oriented LSB scale. Progress: `fathomsdr broadcast` and the app view hear broadcast FM, and the other modes work from recordings. `broadcast` and `audio` also take a live receiver, tested with a made-up one. Open: real receivers ([#31](https://github.com/fathomradio/fathomsdr/issues/31)), live ones in the app view, and the choice of an output, for which a browser asks to use the microphone.
- [ ] **R007** Decode FM stereo with pilot indication and smooth weak-signal mono fallback, force mono and provide regional 50 or 75 µs de-emphasis. Decode C-QUAM AM stereo. Progress: pilot, gradual fall back to mono, forced mono and 50 or 75 µs, from ITU-R BS.450 and tested with made-up stations ([#34](https://github.com/fathomradio/fathomsdr/issues/34)). C-QUAM from the rules of the United States, 47 CFR 73.128, with its pilot, the same way back to mono and forced mono, tested with made-up stations. Open: stations of both kinds off the air.
- [ ] **R008** Parse RDS and RBDS service name, program ID and type, North American call, scrolling text, RadioText and tagged artist and title. Mark incomplete fields and reject corrupt data. Progress: name, identity, kind, American call letters, changing names, text and clock, from the RBDS standard of 1998, with gaps shown and bad blocks left out ([#34](https://github.com/fathomradio/fathomsdr/issues/34)). Decided on 2026-12-24: tagged artist and title are left out, because their document needs terms that were not accepted. Open: stations off the air.
- [ ] **R009** Scan broadcast FM in 100 or 200 kHz steps and AM in 9 or 10 kHz steps by region. Show progress, cancel, persist a selectable station list, mark stations on the spectrum and highlight the tuned channel. Progress: `fathomsdr stations` and the app view search what one capture holds, on each raster, with progress, cancel, a kept list and marks on the waterfall. `stations` also moves a live receiver through the whole band, tested with a made-up one. Open: stations off the air, and the same in the app view.
- [ ] **R010** Simulate each demodulator including stereo and broadcast metadata. Populate a logging draft from the listening frequency and retain the distinction between capture center and tuned signal. Progress: `fathomsdr simulate` and the app view make signals in AM, narrow FM, both sidebands, Morse and stereo broadcast FM, and tests hear each one as what it is. The two stereo stations send a name and a text. The app view fills in a contact from the frequency listened on and the time in the recording and saves it as ADIF, and `fathomsdr draft` opens one in FathomLogger for review. The centre of the capture is in neither. Open: a live receiver.

## Receiver details

- [ ] **R011** Apply live gain steps, automatic gain, oscillator correction, HF direct-sampling options and device-specific upconverter and bias rules. Detect tuner contention and reidentify devices across USB renumbering. Progress: gain steps, automatic gain, correction, direct sampling and a bias supply for an RTL-SDR, and a serial number that finds a receiver on another port. A server in use is told. The gain can be changed while it runs, and `--converter` keeps the frequencies on the air with a converter before the receiver ([#70](https://github.com/fathomradio/fathomsdr/issues/70)). Open: a check with real receivers.
- [ ] **R012** Retain absolute listening frequency through capture retunes. Recenter away from the DC spike when a filter crosses the sampled edge and separate mute from metadata processing. Progress: a receiver keeps its dial when the capture moves, also when the operator turns the radio's own dial, and a passband outside the new capture is refused. A scan moves the capture to memories outside it, and a receiver is tuned beside the signal, away from its own centre ([#65](https://github.com/fathomradio/fathomsdr/issues/65)). When the dial of one signal is turned until its filter reaches the edge, the capture moves beside it, and muting leaves the squelch and what it tells alone ([#70](https://github.com/fathomradio/fathomsdr/issues/70)). Open: a check with real receivers.
- [ ] **R013** Resolve regional station calls and rotating slogans separately from song metadata. Show incomplete text, require repeated characters, correct small block errors and clear stale metadata on retune. Progress: all of it works with made-up stations ([#34](https://github.com/fathomradio/fathomsdr/issues/34)). Open: stations off the air.

## Acceptance exercise

Replay calibrated stereo, corrupted metadata and two signals straddling a capture boundary. Verify regional scan spacing, fallback to mono and retuning without duplicate stations. Stall a subscriber and confirm other streams continue with no output to the device.
