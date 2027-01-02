<h1><img src="brand/wordmark.svg" alt="FathomSDR" height="56"></h1>

Look at and listen to timestamped I/Q recordings with several receivers at once, scan them, and pass their signals to decoders. There is a command line and an [app view](#app-view). Everything runs offline and only receives. It can also receive, record and serve I/Q from an [RTL-SDR](#receive-from-an-rtl-sdr), from [Airspy, HackRF, SDRplay and others](#receive-through-soapysdr), from a [KiwiSDR](#receive-from-a-kiwisdr) or from a [sound input](#receive-live). None has been tried on real equipment yet.

Part of the [Fathom suite](https://github.com/fathomradio/fathom). See the [architecture](docs/architecture.md), [roadmap](docs/roadmap.md) and [contribution workflow](CONTRIBUTING.md).

## Try it

Use stable Rust with Cargo. No network, radio or account is needed for the example.

```sh
cargo run --locked -q -p fathomsdr-cli -- plan 7100000 192000 6000 7074000:3000 7140000:6000
```

```text
RX 1 | offset -26000 Hz
RX 2 | offset +40000 Hz
```

The source is centered at 7.1 MHz with 192,000 complex samples per second and a 6 kHz guard at each edge. Supply each receiver as `center_hz:width_hz`. Both requested intervals fit within the usable 180 kHz. Run `fathomsdr --help` for the argument order. Invalid requests exit with code 2 and write diagnostics to stderr.

### Receive live

```sh
cargo run --locked -q -p fathomsdr-cli -- record live:test night.sigmf-meta --center 7100000 --rate-in 96000 --seconds 10
```

`live:test` makes its signals on this computer: a steady tone 10 kHz above the center and a keyed one 5 kHz below it. With `--gain 34` or more they overload it. `pipe` and `serve` take a live source in place of a recording, with the same `--center`, `--rate-in`, `--gain` and `--seconds`. A gap in the samples is reported, marked in the recording and followed by the right time.

`fathomsdr record` also puts the recording on the list that all Fathom apps on this computer share. `fathomsdr recordings` prints that list, with the files that the other apps recorded. With `--station 127.0.0.1:7311`, `record` and `schedule` also add a line to the list on the station panel when they are done.

Many radios and receivers give I and Q on a sound input, I on the left channel and Q on the right. `live:sound` reads the usual input and `live:sound=NAME` another one:

```sh
cargo run --locked -q -p fathomsdr-cli -- inputs
cargo run --locked -q -p fathomsdr-cli -- pipe live:sound=NAME 7030000:500:cw --center 7050000 --rate-in 96000
```

`inputs` lists the inputs with two channels and the rates they offer. `--center` is where the radio is tuned, since a sound input does not tell. With `--center dial` it comes from the radio of a `fathom-stationd` on this computer and follows its dial, and `--offset HZ` says how far the middle of the capture is above the dial. After each turn 0.15 s are left out. The station asks the radio a few times a second, so signals can be labelled with the old frequency for a moment. When signals are heard on the wrong side of the center, add `--order qi`. Tried so far only with a made-up card and radio.

On Linux, building needs the ALSA headers (`libasound2-dev` on Debian and Ubuntu, `alsa-lib-devel` on Fedora).

### Receive from an RTL-SDR

The receiver's own program `rtl_tcp` reads the USB stick, and FathomSDR takes the samples from it. Nothing in between can transmit.

1. Install the driver, which has `rtl_tcp` and `rtl_test` with it. An RTL-SDR Blog V4 needs a recent one: follow the [maker's guide](https://www.rtl-sdr.com/V4), since the package of a distribution can be too old for it.
2. Plug the receiver in and check it with `rtl_test -t`.
3. Start `rtl_tcp` and leave it running.
4. In a second window, listen or record:

```sh
cargo build --release --locked -p fathomsdr-cli
target/release/fathomsdr record live:rtl 40m.sigmf-meta --center 7100000 --rate-in 1024000 --gain 30 --seconds 10
target/release/fathomsdr pipe live:rtl 7074000:3000:usb --center 7100000 --rate-in 1024000 --rate 48000 \
  | aplay -t raw -f S16_LE -c 1 -r 48000
```

The first line it prints names the tuner and the gain. After that, `inspect`, `scan` and the [app view](#app-view) read the recording, and `serve` and `hunt` take `live:rtl` too.

| Option | |
| --- | --- |
| `live:rtl=HOST:PORT` | Where `rtl_tcp` runs, 127.0.0.1:1234 unless told. It can be another computer in your network, started there with `rtl_tcp -a ADDRESS`. The connection has no password and no encryption, so keep it off the internet |
| `--rate-in` | 225001 to 300000 or 900001 to 3200000. Many computers lose samples above 2400000 |
| `--gain DB` | The nearest step the tuner has. Without it the tuner sets its own |
| `--ppm N` | How far the oscillator is off. Tune to a carrier you know to find it |
| `--direct i` or `q` | Shortwave without the tuner, on receivers wired for it, usually `q` on an RTL-SDR Blog V3. Not for a V4, which tunes shortwave by itself |
| `--bias-tee on` | A voltage on the antenna socket for an amplifier. Never with an antenna that is a short circuit for direct current. It is switched off when the program ends or is stopped with Ctrl+C, but stays on when it is killed or the computer crashes. Then unplug the receiver |

`rtl_tcp` serves one program at a time and never says when it cannot do something. If a signal is not where it should be, look at what `rtl_tcp` prints.

Tried so far with the code of `rtl_tcp` and a made-up receiver behind it, at 250,000 and 2,400,000 samples a second on Linux.

### Receive from a KiwiSDR

A [KiwiSDR](http://kiwisdr.com) is a shortwave receiver, 0 to 30 MHz, that is reached over the network. FathomSDR takes one of its channels, which is 12 kHz wide:

```sh
target/release/fathomsdr inputs live:kiwi=HOST
target/release/fathomsdr pipe live:kiwi=HOST 7074000:3000:usb --rate 48000 \
  | aplay -t raw -f S16_LE -c 1 -r 48000
target/release/fathomsdr record live:kiwi=HOST 40m.sigmf-meta --center 7030000 --seconds 60
```

- `HOST` or `HOST:PORT` is the receiver's name or address. The port is 8073 unless told.
- The receiver has a rate of its own, usually 12000, so `--rate-in` is left out.
- `--gain DB` is from 0 to 120. Without it the receiver sets its own, and the strength of a recording then goes up and down with it.
- `broadcast` hears an AM station 6000 Hz wide, because there is no room for more, and `stations live:kiwi=HOST am` takes a minute and a half for the band. FM is out of its reach.
- A password goes into the environment variable `FATHOMSDR_KIWI_PASSWORD`. It is not shown, but the connection has no encryption.

Many KiwiSDRs are open to the public, and each belongs to somebody. The owner decides how many programs other than a browser may connect and for how long. Look at the receiver's own page first and keep to what it says. FathomSDR appears there as `FathomSDR`, takes one channel, and never connects again by itself. A search through a whole band belongs on a receiver of your own.

The times in a recording are when the samples arrived, so they are late by the way through the network. Tried so far only with a made-up receiver.

### Search and scan with a receiver

A receiver that FathomSDR can tune, `live:rtl`, `live:kiwi` or `live:soapy`, does what the commands for recordings do:

```sh
target/release/fathomsdr stations live:rtl fm --rate-in 2400000 --bank stations.csv
target/release/fathomsdr broadcast live:rtl 100100000 station.wav --rate-in 1200000 --seconds 30
target/release/fathomsdr scan live:rtl 7030000:500:cw 14060000:500:cw 145500000:12000:fm --rate-in 1024000
target/release/fathomsdr audio live:rtl 7100000:2700:lsb net.wav --rate-in 1024000 --seconds 60
```

- `stations` moves the receiver through the whole band, in a few seconds for FM at 2,400,000 samples a second. Use `fm-200` in the Americas.
- `scan` puts memories that are close together into one capture and moves on when each had its turn. It prints what it hears at once, with the time in UTC, and goes on until Ctrl+C or for `--seconds`. A signal that never ends holds the scan. Lock that memory out in its bank.
- `audio` and `broadcast` need `--seconds`.
- `--center` can be left out in these and in `pipe`. The receiver is then tuned beside the signal when the rate leaves room, because many receivers make a signal of their own at the center. With `--center`, a scan stays there.

### See a receiver in the browser

Build the page once, as in [App view](#app-view), and start the receiver with it:

```sh
target/release/fathomsdr window live:rtl --center 7100000 --rate-in 1024000
```

Open http://127.0.0.1:43122 in a browser on the same computer. `live:test`, `live:sound`, `live:kiwi` and `live:soapy` work there too. Keep the program running while you listen, and end it with Ctrl+C.

- The waterfall goes on with what arrives. **Back 5 s** and the slider play what was received before, for up to ten minutes or 256 MB, which is about two minutes at 1,024,000 samples a second from an RTL-SDR. **Live** goes back to now.
- **Center** and **Gain** change the receiver. A change of center is marked in the waterfall. A receiver that you tune outside the picture takes the center with it.
- **Width** is how much the receiver takes in at once, where it can be chosen: with `live:rtl`, `live:soapy` and `live:test`. What was received before is then gone. When the receiver refuses a width, it goes on with the old one and says why.
- **Search** under **Broadcast stations** moves the receiver through the whole band and back. Nothing is heard until it is done.
- A receiver that is unplugged or ends is told, and what is kept can still be played.

Only this computer can reach the page, and a website open in the same browser cannot tune the receiver. Nothing is recorded to a file. Use `record` for that. Tried so far only with made-up receivers.

### Change a receiver while it runs

`--control stdin` takes changes from the keyboard, one on each line:

```sh
target/release/fathomsdr pipe live:rtl 7030000:500:cw --rate-in 1024000 --control stdin --udp 127.0.0.1:7355
```

| Line | |
| --- | --- |
| `gain 30`, `gain auto` | The gain. The receiver says which step it took |
| `center 7100000` | Tunes the receiver. Not in `scan` and `stations`, which move it themselves |
| `dial 7035000` | Only in `pipe`: listen there. When the filter would reach the outer 5% of the capture, the receiver is tuned beside the new dial. The old one is heard until it is there |
| `mute`, `unmute` | Only in `pipe`: silence, while the squelch goes on and tells |

What cannot be done is told, and the receiver goes on as it was. After each change of gain or center 0.15 s are left out, or more with an RTL-SDR at a low rate. `radios` does not take it.

`live:rtl`, `live:kiwi` and `live:soapy` also have:

- `--center last` tunes to where the receiver was last used. `inputs live:rtl` shows that, with the gain, the rate and what the receiver is. It is kept in a small file on this computer, for each receiver by its serial number, or by its address with `rtl_tcp` and a KiwiSDR. Searches and scans do not change it.
- `--converter HZ` is for a box before the receiver that moves shortwave up, such as `--converter 125000000`, or one that moves microwaves down, such as `--converter -9750000000`. All frequencies, also those in a recording, are then the ones on the air. Use the converter's real frequency when you know how far it is off. Leave this out for a converter that is built into the receiver and switched by its driver, as in an RTL-SDR Blog V4. It does not go with `--direct`, and a converter that turns the band around is not supported.

Tried so far only with made-up receivers.

### Receive through SoapySDR

[SoapySDR](https://github.com/pothosware/SoapySDR/wiki) has drivers for Airspy, HackRF, SDRplay, RTL-SDR and other receivers. It is a library in C++, so FathomSDR is built with it only when you ask:

```sh
sudo apt install libsoapysdr-dev soapysdr-module-airspy soapysdr-module-hackrf
cargo build --release --locked -p fathomsdr-cli --features soapy
target/release/fathomsdr inputs
target/release/fathomsdr record live:soapy=driver=airspy,serial=SERIAL 40m.sigmf-meta --center 7100000 --rate-in 3000000 --seconds 10
```

These are the packages of Debian and Ubuntu. For an SDRplay, install the maker's API and then [its driver](https://github.com/pothosware/SoapySDRPlay3). `inputs` lists the receivers it finds under the name that opens them, after the sound inputs. The serial number finds the same receiver on another USB port. With one receiver, `live:soapy` is enough. `inputs live:soapy=driver=airspy` shows what it is: its firmware when the driver tells, what it tunes, its rates, gain and sockets, and where it was last used.

- `--rate-in` and `--gain` are refused with what the receiver takes, when its driver tells. Without `--gain` the receiver sets its own, or keeps what the driver chose when it cannot. The first line says which.
- `--ppm N` corrects the oscillator where the driver can, and `--antenna NAME` picks a socket.
- A frequency outside the range that the driver gives is tried and told, since some drivers do not know of a converter in the receiver.
- Only receiving is ever asked of a device, also when it can transmit, as a HackRF can.
- `--bias-tee on` puts a voltage on the antenna socket, where the driver has a switch for it, as those of RTL-SDR, Airspy, HackRF and SDRplay do. The [warnings above](#receive-from-an-rtl-sdr) hold here too. A driver can fail to do it without telling, so check with a meter.

Tried so far with a made-up receiver, and with SoapySDR's own RTL-SDR driver over a made-up USB stick, on Linux.

### Make signals to try

```sh
cargo run --release --locked -q -p fathomsdr-cli -- simulate modes all.sigmf-meta
```

```text
wrote 5 s of made-up signals | all.sigmf-meta
7062000 Hz | CW | Morse: TEST
7075000 Hz | LSB | 1200 Hz tone
7088000 Hz | USB | 800 and 1500 Hz tones
7120000 Hz | AM | 1000 Hz tone
7135000 Hz | FM | 600 Hz tone
```

`simulate fm` makes three broadcast stations instead, for `stations` and `broadcast`. Every other command reads the result like any recording. Nothing in it was heard on the air.

### Open a recording of another program

Many receiver programs write I/Q as a WAV file with two channels. The [app view](#app-view) opens it as it is: choose the file with **Open recording…**. For the other commands, `import` makes a SigMF recording of it:

```sh
cargo run --release --locked -q -p fathomsdr-cli -- import evening.wav evening.sigmf-meta
```

- It reads 8, 16, 24 and 32-bit samples, also in files over 4 GB and in files that were cut off. The WAV file is not changed. The copy needs about as much space again, or a third more from 24 bits.
- The center and the start are taken from the file, or else from a name such as `NAME_20270101_120000Z_7100kHz.wav`. When neither has the center, give it with `--center 7100000`. The app view asks for it.
- Some programs write local time, and the file does not tell. Compare the start that is shown, and put it right with `--start 2027-01-01T12:00:00Z`. The app view takes it as it is, so check the time before you log a contact from it.
- When upper and lower sideband are exchanged, use `--order qi` and open the SigMF recording.

Tried with the files of three other programs: medium wave and shortwave stations are at their frequencies.

### Inspect a recording

```sh
cargo run --locked -q -p fathomsdr-cli -- inspect examples/two-captures.sigmf-meta
```

```text
cu8 | 48000 samples/s | 2 captures | 96 samples
capture 0 | sample 0 | 7074000 Hz | gain 20.0 dB | start | 64 samples | clipped 0
capture 1 | sample 64 | 7100000 Hz | gain 20.0 dB | discontinuity | 32 samples | clipped 3
```

Recordings use [SigMF](https://sigmf.org), as described in the [recording format](docs/architecture.md#recording-format). The synthetic example has a tone, then a retune one second later whose first three samples overload the converter. The data file is the metadata path ending in `.sigmf-data` unless you pass it as a second argument. The command rejects recordings that are truncated or missing a declared capture.

### Scan memories

```sh
cargo run --locked -q -p fathomsdr-cli -- scan examples/scan-net.sigmf-meta 7094000:3000:am 7100000:3000:am 7106000:3000:am --hang 0.5 --tunes
```

```text
24000 samples/s | 3 memories | dwell 0.15 s | hang 0.5 s | open 8.0 dB, close 5.0 dB
0.000 s | tune RX 1 7094000 Hz AM 3000 Hz
0.164 s | tune RX 2 7100000 Hz AM 3000 Hz
0.329 s | tune RX 3 7106000 Hz AM 3000 Hz
0.493 s | tune RX 1 7094000 Hz AM 3000 Hz
0.658 s | tune RX 2 7100000 Hz AM 3000 Hz
0.822 s | tune RX 3 7106000 Hz AM 3000 Hz
0.847 s | open RX 3 7106000 Hz AM 3000 Hz | SNR 18.9 dB
1.227 s | close RX 3
1.727 s | tune RX 1 7094000 Hz AM 3000 Hz
1.891 s | tune RX 2 7100000 Hz AM 3000 Hz
end 2.000 s | 8 tunes | 0.38 s of audio
```

Each memory is `FREQ_HZ:WIDTH_HZ:MODE`, where the mode is `am`, `fm`, `usb`, `lsb` or `cw`. The scanner listens on each memory for the dwell, stops when a signal rises 8 dB over the measured noise floor, and moves on once the signal has been gone for the hang time. The synthetic recording holds noise and an AM carrier on 7.106 MHz from 0.5 to 1.2 s. The scan had just left that memory when the carrier came up, so it stops on the next visit. `--tunes` lists every stop; without it only openings, closings and skipped memories are printed. `--dwell`, `--open` and `--close` change the other settings. A memory outside the recording's bandwidth is reported once and skipped. See [detection and scanning](docs/architecture.md#detection-and-scanning).

Add a Maidenhead grid as a fourth field, such as `7106000:3000:am:FN31`, to place a memory on the map. With `--publish [127.0.0.1:7311]` the scan sends each opening on a memory with a grid to `fathom-stationd` as an `sdr` map observation, then prints how many it sent. Memories without a grid are never published, the station address must be on loopback, and publishing sends nothing to a radio. A station older than API 1.4 refuses the hello and the scan still prints its report.

### Hear where the logger's stations are on

FathomLogger ranks the stations worth a call. A receiver that runs now can tell which of them have a signal at this moment, all at once, while your radio stays where it is:

```bash
fathomsdr hunt live:sound --center dial --rate-in 96000 --as "Loop"
fathomsdr hunt live:test --center 14050000 --rate-in 96000
```

- It needs `fathom-stationd` and FathomLogger open on this computer. The logger's list comes over the station, and with **Scan these stations** in the logger the scan leaves out the ones where this receiver hears nothing.
- It listens where a signal of that mode would be, for CW, SSB, AM, FM and RTTY, and calls 8 dB over the noise of that width a signal. One is kept for 10 seconds, so a pause between two calls does not count as silence.
- It knows that something is there, and not whose signal it is. Digital modes are left out, because their stations share a channel and only a decoder tells them apart.
- For a second receiver, on another band for example, start the command once more with another `--as` name. The logger uses both.
- It hears only the piece of the band that the receiver gives, without the outer 5 % on each side and 60 Hz around the middle. The logger knows nothing about stations outside.
- While a Fathom app transmits, and for half a second after, it listens to nothing. Nothing is tuned, logged or sent on the air.

Tried so far only with the made-up signals of `live:test`.

### Keep memories in a bank

```sh
cargo run --locked -q -p fathomsdr-cli -- memories list examples/memories.csv
cargo run --locked -q -p fathomsdr-cli -- scan examples/scan-net.sigmf-meta --bank examples/memories.csv --group Nets --hang 0.5
```

```text
Evening net | 7106000 Hz AM 3000 Hz | group Nets | FN31
Calling | 7098000 Hz LSB 2700 Hz | group Nets
Beacon | 7101500 Hz CW 500 Hz | group Beacons | locked out
3 memories
24000 samples/s | 2 memories | dwell 0.15 s | hang 0.5 s | open 8.0 dB, close 5.0 dB
0.683 s | open Evening net 7106000 Hz AM 3000 Hz | SNR 18.8 dB
1.223 s | close Evening net
end 2.000 s | 7 tunes | 0.54 s of audio
```

A bank is a CSV file you can edit in a spreadsheet; [its columns](docs/architecture.md#memory-banks) are the label, frequency, width, mode, optional grid and group, and a lockout for scans. `--bank` can be repeated and mixed with memories typed on the command line. `memories list --find` searches by label or group, or by a frequency in Hz that falls in the passband. `memories add FILE LABEL 7106000:3000:am:FN31 --group Nets` adds one. A file with a mistake is refused as a whole, with the line number.

`memories import CHIRP.csv FILE` and `memories export FILE CHIRP.csv` exchange lists with [CHIRP](https://chirpmyradio.com/projects/chirp/wiki/MemoryEditorColumns). CHIRP has no width, so an import uses the usual width for each mode, and rows in modes FathomSDR cannot hear, such as D-STAR, are listed and left out. Every exported row has transmit off. Check it before you load it into a radio.

### Record receiver audio

```sh
cargo run --locked -q -p fathomsdr-cli -- audio examples/scan-net.sigmf-meta 7106000:3000:am net.wav --squelch
```

```text
7106000 Hz AM 3000 Hz | 8000 Hz audio | squelch open 8.0 dB, close 5.0 dB
0.524 s | open | SNR 18.8 dB
1.224 s | close
wrote 0.70 s of audio in 1 run | complete | net.wav and net.json
```

The receiver's audio goes to a mono 16-bit WAV file. `--squelch` keeps only what is heard while a signal holds the squelch open, and `--open` and `--close` change its thresholds. The squelch opens a little after the carrier starts at 0.5 s because the noise floor is first measured about 0.68 s into the capture. `net.json` gives the audio rate, receiver, squelch and, for each continuous run, where it starts in the file and the capture's UTC at that point. It also says whether any samples were lost. Existing files are never overwritten. See [audio recordings](docs/architecture.md#audio-recordings).

Weak and strong signals come out about equally loud. `--fixed-level` keeps the audio as strong as the signal is in the capture, which for many receivers is too quiet to hear. FM is the same either way.

For listening, `--blanker` silences impulses such as ignition and power-line noise in the capture, and `--reduce 12` lowers steady hiss in the audio by up to 12 dB. Both are off by default. Leave them off when the audio is for a decoder. See [noise treatment](docs/architecture.md#noise-treatment) for what each one gained in tests and where it costs.

### Pipe a receiver into a decoder

```sh
cargo run --locked -q -p fathomsdr-cli -- pipe RECORDING.sigmf-meta 7030300:500:cw --speed 2 \
  | fathom serve --raw-s16 --sample-rate 8000 --dial-khz 7030.3 --call N0CALL --telnet 127.0.0.1:0
```

`pipe` writes one receiver's audio to standard output as raw 16-bit little-endian mono, the same samples `audio` writes to a WAV file. Messages go to standard error. The example feeds FathomCW's listener, which reads that format on standard input; give it the receiver's frequency as its dial. `--speed` paces the output at that many times real time, for a decoder that expects a live source; without it the recording is sent as fast as it reads. The squelch and noise options are the same as for `audio`.

The format is always signed 16-bit little-endian, with ±1.0 full scale at ±32767:

| | Channels | Rate |
| --- | --- | --- |
| Audio modes | Mono | 8000 Hz unless the capture rate needs another. The first message says which |
| `iq` mode, such as `7030000:12000:iq` | Stereo: I on the left, Q on the right, with the frequency you gave at 0 Hz | At least twice the width, as above |
| With `--rate HZ` | As above | Exactly `HZ`, from twice the width to 384000 |

`--udp 127.0.0.1:7355` sends the same bytes as UDP datagrams of up to 960 bytes to a program on this computer, in real time unless `--speed` says otherwise. Many decoders that read UDP audio expect 48000 Hz mono, so add `--rate 48000`. A program that is slow or not running misses datagrams and never holds up the source. The number missed is reported at the end.

For a decoder that only listens to a sound device or virtual audio cable, pass standard output to your system's player and name the cable. On Linux with ALSA's loopback device:

```sh
fathomsdr pipe RECORDING.sigmf-meta 7030300:500:cw --rate 48000 --speed 1 \
  | aplay -D hw:Loopback,0 -t raw -f S16_LE -c 1 -r 48000
```

Never name your radio's sound device there: a radio with VOX on would transmit the audio.

### Listen to broadcast stations

```sh
cargo run --locked -q -p fathomsdr-cli -- stations RECORDING.sigmf-meta fm --bank stations.csv
cargo run --locked -q -p fathomsdr-cli -- broadcast RECORDING.sigmf-meta 100100000 station.wav
```

`stations` lists the broadcast stations a recording holds: `fm` every 100 kHz, `fm-200` every 200 kHz as in the Americas, `am` every 9 kHz, `am-10` every 10 kHz and `sw` every 5 kHz in the shortwave broadcast bands. It needs 0.4 seconds on each frequency. `--bank` keeps the list as memories in a new file. A station at the very edge of the recording is left out.

`broadcast` writes one FM station with its left and right sound. When the signal gets weak it goes over to mono little by little, as stereo needs a much stronger signal. `--mono` always gives mono. The treble is set for 50 µs. Use `--75us` for stations in the Americas and South Korea.

Below 30 MHz `broadcast` writes an AM station. A few of them send stereo (C-QUAM). It is heard when the station's pilot is there and the signal is strong enough, and otherwise you hear what plain AM gives. `--width` is how much of the station is heard, from 2000 to 20000 Hz, and 10000 Hz unless you say so. `--fixed-level` leaves the sound as strong as the station is in the capture. In the app view, choose the mode **AM stereo**.

The app view does the same: choose **Search** under **Broadcast stations**, then a station. The list is kept on this device.

Many FM stations also send their name, the kind of program and a text such as the song (RDS, called RBDS in the Americas). Both the app and `broadcast` show them as they come:

- A name counts only when it came twice, whole and in order. Some stations send slogans or the song in its place, a few letters at a time. Those are listed as sent in turn, and never taken for the station's name.
- In the app, letters of the text that have not come yet show as `_`.
- With the treble at 75 µs, the kind of program is read by the American table and the call letters are worked out from the station's code. They can be wrong, as some stations use another's code.
- A retune clears everything.

### Serve I/Q and audio to other Fathom programs

```sh
cargo run --locked -q -p fathomsdr-cli -- serve examples/scan-net.sigmf-meta 7106000:3000:am --clients 2
```

```text
serving on 127.0.0.1:7312 | I/Q at 24000 S/s | audio at 8000 Hz from 7106000 Hz AM 3000 Hz
waiting for 2 client(s)
```

`serve` offers the recording as a [receive stream](https://github.com/fathomradio/fathom/blob/main/docs/receive-streams.md): the capture's I/Q, and one receiver's audio when you name one. It starts once `--clients` programs have connected (1 unless told) and sends in real time, or at `--speed` times that. Programs can join and leave while it runs. `--as "40 m"` gives the stream a name, which FathomCW, FathomDigital and the station panel show, and picks a free port, so several can run at once. One that falls behind loses its own oldest blocks and is told how many. The squelch and noise options are the same as for `audio` and affect only the audio.

While a live receiver is overloaded, a line on standard error says so, at most every 10 seconds. Each block of the stream also tells it to the program that reads it.

`radios` serves several radios from one program. Write a file with one on each line, a name and what would follow `serve`:

```text
# shack.txt
40 m = live:sound="USB Audio, 1" --center dial --rate-in 96000
Second receiver = live:sound=NAME --center 14050000 --rate-in 192000 --clients 1
```

```sh
cargo run --locked -q -p fathomsdr-cli -- radios shack.txt
```

Each line of output starts with the radio's name. None starts unless all of them can. After that, one that fails or is unplugged leaves the others running, and it is served again only after a new start. FathomCW copies them side by side with one `--iq-stream NAME` each.

It listens on this computer only. Clients choose what they receive and cannot tune or key anything.

### Schedule recordings

```sh
cargo run --locked -q -p fathomsdr-cli -- schedule examples/scan-net.sigmf-meta examples/net.schedule out
```

```text
source 2026-01-01T00:00:00Z to 2026-01-01T00:00:02Z
plan beacon-1 | 2026-01-01T00:00:00Z | 0.500 s | 7100000 Hz
plan net-1 | 2026-01-01T00:00:00.400000000Z | 1.000 s | any frequency
plan beacon-2 | 2026-01-01T00:00:01Z | 0.500 s | 7100000 Hz
plan ft8-1 | 2026-01-01T00:00:01.250000000Z | 1.000 s | 14074000 Hz
conflict beacon-2 and ft8-1 | overlap from 2026-01-01T00:00:01.250000000Z on different frequencies
beacon-1 | 12000 samples | 1 captures | complete
net-1 | 24000 samples | 1 captures | complete
beacon-2 | 12000 samples | 1 captures | complete
ft8-1 | 0 samples | 0 captures | missed: no samples in the window; source tuned to 7100000 Hz for part of the window
```

Each line of [`examples/net.schedule`](examples/net.schedule) is `NAME START SECONDS`, with optional `every=SECONDS` and `count=N` to repeat it and `center=HZ` for the frequency it needs. Every window the source covers is copied, with its original samples, into `out/NAME-N.sigmf-meta` and `.sigmf-data`. A window the source covered only in part is still written and says why. The third beacon falls after the source ends and is not listed. `ft8` needs 14.074 MHz, so it conflicts with `beacon-2` and gets nothing from a capture on 7.1 MHz. Add `--check` to print the plan without writing. The scheduler never starts or retunes a receiver. See [scheduled recordings](docs/architecture.md#scheduled-recordings).

## Log a station

`draft` opens a contact in FathomLogger for a station heard in a recording. It goes through `fathom-stationd` on this computer, and nothing is saved until you do it there:

```sh
cargo run --locked -q -p fathomsdr-cli -- draft examples/scan-net.sigmf-meta 7106000:am N0CALL --at 2.5
```

The frequency is the one you listened on, not the center of the capture. The time comes from the recording. With no logger connected, no draft is sent.

## App view

The app view shows a recording or a [live receiver](#see-a-receiver-in-the-browser) as a waterfall, with up to eight receivers you can place on it and hear together. It needs Node 24, `wasm-bindgen` 0.2.130 (`cargo install wasm-bindgen-cli --version 0.2.130`) and read access to the Fathom foundation.

```sh
npm run foundation   # checks out the pinned waterfall, theme and UI packages
npm ci
npm run wasm         # builds the receiver for the browser
npm run build
npm run preview      # http://127.0.0.1:43122, this computer only
```

Choose a recording's `.sigmf-meta` and `.sigmf-data` files together, or a `.wav` file with [I/Q of another program](#open-a-recording-of-another-program), or try the simulated recordings: **All modes** has AM, narrow FM, both sidebands and Morse, and **FM broadcast** has a strong stereo station, a weak one and a mono one. Click one in the list to hear it. They are made on this device, and stations found in them are not kept. Click a signal to put a receiver on it, or type a frequency. The cursor shows the frequency and the passband a click would give. Drag the selected receiver to tune it, or an edge of its passband to make it wider or narrower. With the waterfall in focus, the arrow keys tune it: 10 Hz for sidebands and Morse, 1 kHz for AM and narrow FM, a channel for broadcast FM, and ten times as much with Shift or Page Up and Page Down. What is heard changes once, when you let go. Each receiver has its own mode, width, squelch, noise blanker, noise reduction, volume and mute. **Back 5 s** and the slider replay any part. Zoom in frequency, or show 10 s, 1 min or 10 min at a time. A retune is marked with a dashed line, and a receiver that does not fit the new frequency says so. A bar at the left marks where the receiver was overloaded, with how much of the part shown that is. Signals there may be distorted or not real at all. In a very long part only some of the samples are looked at, and the page says so.

The receivers and the waterfall are worked out on several processor cores, all but one. The file is read a piece at a time on this device and sent nowhere; the built page is not allowed to connect to any other host. By itself it plays recordings. Started with `fathomsdr window`, it also tunes that receiver. Nothing in it can key a radio. There is no installer yet.

**Help** has the first steps, this manual with a search, the keyboard shortcuts, radio terms, and what the app uses the internet for. The manual opens again where you stopped reading, and what plays goes on. `?` shows the shortcuts and `S` the **Settings**, where the theme, units and zoom are.

**Support report**, under **Help › About and support**, says what is open, how it is heard and what went wrong. The name of the recording, its frequencies and calls are left out. Read it, add what happened, and save or copy it: nothing is sent.

**Log this station…** on the chosen receiver fills in a contact with its frequency, its mode and the time at that place in the recording, and saves it as an ADIF file for a logger. Made-up signals, FM broadcast stations and stations in AM stereo cannot be logged.

## Verify

Install rustfmt, Clippy and cargo-deny. Run these checks from the repository root.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --locked --all-targets -- -D warnings
cargo test --workspace --locked
cargo deny check
```

With the SoapySDR library and a C++ compiler, also check the receivers behind it. The test builds a made-up driver and looks for no others:

```sh
cargo clippy --locked -p fathomsdr-cli --all-targets --features soapy -- -D warnings
cargo test --locked -p fathomsdr-cli --features soapy --test soapy
```

For the app view, run `npm run typecheck`, `npm run lint`, `npm test` and `npm run build` after the steps in [App view](#app-view).

The crates are private to the workspace. The source is under the GNU General Public License, version 2 or later: [LICENSE](LICENSE). Built programs contain Apache-2.0 libraries and are distributed under version 3 or later. [NOTICE.md](NOTICE.md) has the copyright notice and the parts under other licenses.
