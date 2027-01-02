<h1><img src="brand/wordmark.svg" alt="FathomCW" height="56"></h1>

FathomCW is a multi-channel CW (Morse) decoder and skimmer. It copies every Morse signal in a receiver passband at the same time, and each carrier keeps its own speed, whether it is sent by machine, paddle, or straight key, from about 12 to 48 WPM.

The decoder is a single Rust crate. The browser runs it as WebAssembly. The macOS, Windows and Linux apps are a native window around that same page, and decode a sound card they read themselves in native code on several threads. A Raspberry Pi or any other Linux machine without a screen can run the headless listener, which serves a telnet spot port and, when you turn on browser access, the page.

- [Features](#features)
- [Operating](#operating)
- [Offline files](#offline-files)
- [Desktop app](#desktop-app-macos-windows-and-linux)
- [Linux and Raspberry Pi listener](#linux-and-raspberry-pi-listener)
- [Telnet spot port](#telnet-spot-port)
- [Building from source](#building-from-source)
- [Testing and benchmarks](#testing-and-benchmarks)
- [Project layout](#project-layout)
- [License](#license)

## Features

- Decodes every CW signal in the passband at once, each at its own speed and fist.
- Waterfall with call labels on each trace, a tuned-station pane, and keyboard station hopping.
- Click-to-tune over CAT through Hamlib, rigctld, Kenwood TS-2000 sentences, or flrig.
- Receiver audio or I/Q input, from a sound card, an SDR, `rtl_tcp`, or a recording.
- Play the audio of one movable part of the band (receiver audio or I/Q) with AGC, record to tagged WAV files, and play recordings back.
- Spot confirmation across independent copies, with `VALID`, `BUSTED`, and `QSY` quality tags.
- A local telnet spot port for contest loggers, in the standard `DX de` skimmer format.
- Contest helpers: country file lookup, multiplier and dupe colours, log import, and logger contact broadcasts.
- Optional PSK Reporter uploads. Every internet-connected feature is off until you turn it on.

## Operating

Everything you set is kept between runs. **Settings** (or `S`) opens one window with tabs for Station, Radio, Decoding, Spots and alerts, Contest, Waterfall, Memories, Display, Backup, and System. **Help** (or `?`) has the first steps, radio terms, every key, and this text as **Manual**, with a search. It opens where you stopped reading. While Help is open, no key moves the radio.

| Key | Action |
| --- | --- |
| `↑` / `↓` | Select the next station up or down the band |
| `Enter` | Tune the radio to the selected station |
| `←` / `→` | Tune 10 Hz down or up; with Shift, 50 Hz |
| `Esc` | Stop transmitting, close the window on top, or drop the selection |
| `L` | Play the audio of the selected station, or stop it |
| `Ctrl+↑` / `Ctrl+↓` | Widen or narrow the audio filter |
| `C` | Copy the selected call to the clipboard |
| `M` | Save the selected station or the tuned frequency to Memories |
| `W` | Mark the selected call as worked |
| `R` | Start or stop recording |
| `Space` | Pause the waterfall |
| `Page Up` / `Page Down` / `End` | Scroll the live waterfall back and forward, and return to live |
| `+` / `-` / `F` | Zoom in, zoom out, fit to the passband |
| `[` / `]` | Previous or next band |

- **Bands.** The band buttons go to the last frequency you used on that band, or its CW end the first time. With a radio connected they tune it; without one they set the dial label.
- **Clicks.** A single click only selects the station by default; double-click or `Enter` tunes the radio. Set Spots and alerts › Single click to "Tune the radio" if you want a single click to tune. **Double click** there can also open the station in FathomLogger for review; nothing is logged until you save it there.
- **Stations from FathomLogger.** In the desktop app the live waterfall marks the stations of the logger's spot list, from clusters and the other sources you switched on there. Green was heard by an app of your station, blue with a dashed line was only reported by others. A star is something new, a dot something needed, and a dupe is struck out. Point at one for its park, its age and who reported it. A station that FathomCW copies itself keeps its own label, with the star or dot added. Nothing is marked in an unassisted entry. It needs a station service with API 1.37 or later.
- **Use of the band.** A strip under the live waterfall shows how much of the time each frequency had a signal over about 10 minutes, the lighter the more. Green stretches had none for a minute or longer over at least 500 Hz, and no spot in the last 10 minutes. **Clear** goes to the nearest. Your receiver may not hear everyone, so listen and ask before you call.
- **Rewind.** **Rewind** on the live waterfall, or `Page Up`, scrolls the picture back over up to 10 minutes. It stands still there while decoding goes on and new lines are kept, and it says which time its top line has. A wide I/Q picture keeps less, because its lines are long: about 40 seconds at 192 kHz with the automatic FFT size. The labels are always those of now. **Decode again** decodes the last minutes a second time.
- **Labels.** Settings › Waterfall › **Speed and strength on labels** adds the WPM and the SNR to each station's label.
- **Split.** When the selected station works split, the line under its call says so: what it sent (`UP`, `UP 2`, `DN 1`, `QSX 14028`), which station it last answered and how far away, and where the others call. It suggests a frequency near the last answer, or in the middle of what the station said. Without either it suggests none. Two answers to stations away from its own frequency also count, when it never said so. The spot list marks `UP 2` beside such a call. Nothing is tuned: set the split on the radio yourself. The transmit panel reminds you of it.
- **Watch list.** Calls or patterns (`W1AMXY`, `K8AXL?`, `VP8*`, `#` for comments). A confirmed spot of a watched call is starred, beeps, raises a banner, and can raise a desktop notification. The same call on the same kHz stays quiet for 10 minutes.
- **Spot filters.** CQ only, minimum SNR, and a WPM range, on top of the band, call, and confirmed filters.
- **Waterfall and spectrum.** The picture has its own FFT, apart from the decoder, so changing it never changes what is copied. Settings › Waterfall sets the FFT size (automatic gives about 4 Hz bins; longer FFTs draw narrower traces but blur fast keying), the window (Nuttall by default, which keeps a loud signal's skirts off its weak neighbours; Blackman, Hann and Rectangular too) and the lines per second. **Follow the noise** (on by default) keeps the band's noise near black as conditions change, and the waterfall and spectrum each have their own bottom and top level, in dB over the noise or, with it off, in dBFS. The spectrum can be filled, averaged over several lines, and given a peak-hold trace that falls at a rate you pick. Palettes are JSON lists of hex colours from weakest to strongest; Ocean, Vivid (high contrast), Heat, Gray and Night red are built in, and **Open palette…** adds your own, either a plain list such as `["#000000", "#0057ff", "#3dff9a", "#ffffff"]` or `{"name": "Mine", "colors": [...]}`. The frequency scale is labelled at round kHz and shades the CW segment of the band you are on. The audio filter is drawn on the waterfall as a box. Live, you drag it to hear another part of the band without moving the radio; drag an edge to set its width, or turn the wheel over it. Elsewhere on the waterfall or spectrum the mouse wheel zooms around the pointer, keeping the history, and Shift+wheel pans; **Span** in the toolbar does the same. Drag the bar between the spectrum and the waterfall to resize the spectrum, all the way up to hide it, or double-click it. **Frame rate** matches the display by default (up to 360 fps on a fast monitor); a low cap such as 10 fps saves power on long unattended runs or a Pi. **Drawing** picks what draws the waterfall: **Auto** (the default) uses the GPU through WebGL2, which keeps the history on the graphics card and applies the palette and levels as it draws, and falls back to the CPU when there is no WebGL2, the renderer is a software one, or the GPU's first frames are slower than the CPU's. If the GPU context is lost, drawing moves to the CPU and the picture is kept. **GPU** and **CPU** force one or the other. The setting shows what is drawing now, and so does Settings › Diagnostics.
- **Display noise reduction and peak SNR chart.** Settings › Waterfall › **Noise reduction** (Low, Medium, High; off by default) darkens and calms the noise on the live waterfall and spectrum so weak traces stand out. It changes only the picture: decoding and **Play audio** use the receiver as it is. The noise is measured across the band in blocks of about 100 Hz, so a steady carrier is not mistaken for noise. **Peak SNR chart** shows the tuned passband's loudest bin over the noise around it, second by second, for the last five minutes. **Mark** drops A, B, … and the chart gives each stretch's average and peak, for comparing antennas, preamps or filters. It is measured before the noise reduction, so that setting does not change the numbers, and it reads per FFT bin, so a different FFT size shifts it. It works on live input and measures what the audio filter passes (on I/Q before there is a filter, the selected station, as wide as the filter setting). **Darken key clicks** (off by default) darkens the haze beside a loud station whose keying is hard.
- **Decoded text.** Point at a row, a spot or a station's label and the same signal lights up in the other places, with a line on the waterfall. **Pin** keeps a row, and a mark on the waterfall, when its signal goes or you retune; the next signal at that frequency carries on in the same row. **Copy** takes the row's text, and **Delete** removes it until that signal ends and another starts. Pins last until the page is closed. A label also says when a station just asked `QRL?` or gave a report, and shows its newest copy when you point at it.
- **Unsure calls.** The line of the selected station says what speaks for its call: confirmed or not, how many times it was read, and whether it is in your Master.scp. Under the copy, a faint call has others that it may be: another reading in the same copy, a confirmed spot, or a call in Master.scp. They are one or two elements apart in Morse: a dit for a dah, one element lost, or a pause misjudged. Each says why it is offered. Click one to send it to your logger. None of them is ever spotted or put in the copy.
- **Calling frequencies.** Open **Settings › Memories** to tune to a low-power CW calling frequency or an NCDXF beacon frequency. **Follow** there takes one beacon of the NCDXF/IARU project and tunes the radio to each of its five bands in turn. It ends when you tune the radio, open the transmit panel or press **Stop following the beacon**. On a beacon frequency the header says whose turn it is. That goes by the computer's clock, and a beacon may be off the air. 60, 6 and 2 m have no agreed low-power frequency, so theirs open where CW is used. Your radio keeps its mode and offset.
- **Band plan.** Settings › Waterfall draws band edges, the CW segment end, QRP, FT8 and NCDXF beacon frequencies. Pick your IARU region (1, 2 or 3; Region 3 ends CW at 3535 and 7030 kHz) or Contest, which runs CW up to each band's FT8 frequency. **Decode only CW segments** (off by default) drops stations above the CW end: no label, copy, spot, alert, telnet spot or PSK Reporter report. 60 m, 2 m and frequencies outside the bands are never dropped.
- **Themes.** System is the default. On Linux it reads your Qt 6/5 colours (qt6ct, qt5ct, or `kdeglobals`) or your GTK 4/3 theme (the desktop's light or dark preference and accent, `settings.ini`, then the theme's `gtk.css`). On Windows, macOS, and in a browser it follows the OS light or dark setting and accent colour. 29 more are always available, among them Night (red, for dark-adapted eyes), high contrast, colour-safe and grey ones. **Zoom** enlarges the desktop window, as do Ctrl with +, - and 0. Text size, copy text size, spots pane side and width, and the spectrum strip and copy cards can all be changed.
- **Start-up.** Open in the mode you used last, always live, or always with a recording, and optionally start the input straight away.
- **Backup.** Export every setting to a JSON file and import it on another machine. The listener API token and the PSK Reporter switch are never exported.

The copy pane can pause, clear, and lock one channel so it stops following. The spot list sorts by column, filters by band, call, or confirmed state, drops rows older than the TTL, and exports the rows on screen to CSV or ADIF.

## Offline files

Offline mode does not need a radio. Open a recording and FathomCW copies it in the browser.

| File | How it is read |
| --- | --- |
| WAV (8, 16, 24-bit PCM, 32-bit float, mono or stereo) | Rust |
| MP3, FLAC, Ogg Vorbis | Rust (Symphonia) and, in the browser, the platform audio decoder |
| AAC / M4A | The browser's audio decoder |
| Raw signed 16-bit or float PCM (`.s16`, `.pcm`, `.f32`) | Rust. Set the sample rate in the Offline bar |
| Complex I/Q (`.cf32`, `.cs16`, `.cu8`) | Rust. Set the sample rate; the file is the passband around the dial |
| Stereo I/Q WAV (left I, right Q) named `*-iq.wav`, `*_IQ.wav`, `*_RF.wav`, or `*baseband*.wav`, or tagged `CHAN=I/Q` | Rust |

A dial in the file name (`7025.000kHz`, `7025kHz`, or `7025000Hz`) sets the dial when no radio is connected. Long files are decoded in overlapping 45 second slices, joined where the station pauses, so the page stays responsive.

With browser access on (`--browser`), the headless listener accepts the same upload:

```bash
curl -s -X POST --data-binary @recording.wav \
  'http://127.0.0.1:8787/api/offline?format=auto&dialKhz=7000'
```

An upload is decoded for the caller only. It is not a cluster spot and it is not written to the telnet log.

## Learning Morse

Press **Practice** in the web page or desktop app. **Copy** plays a lesson and scores what you typed: the character course, words, made-up calls, contest exchanges, numbered messages or your own text. **Recording** does the same with real signals: choose a recording, pick a signal and a part of it, and copy it by ear through a 250 Hz filter. You are scored against the decoder's copy, without the words that it could not read. It can be wrong too, so you can give the text that was really sent. The course starts with K and R and adds a character when you copy 90% of a lesson. **Send** gives you text and an on-screen straight key or iambic paddles, worked with the mouse, by touch or from the keyboard, then shows your speed and scores what you sent. Your progress stays in this browser. Practice is unavailable while Live runs, so the decoder can't hear it and spot it, and it never keys a radio.

The same lessons work from the command line. `fathom practice` makes lessons and scores them. It works on files only, with no radio, network or sound device, and nothing in it can reach the spot list or a log.

```bash
fathom practice lesson monday.wav --progress me.json --wpm 20 --effective 10
# Play monday.wav, write what you hear in copy.txt, then:
fathom practice score monday.txt copy.txt --progress me.json
```

The lesson is random groups of the characters you have reached, starting with K and R. `--wpm` is the speed of each character and `--effective` the overall speed. Its answer is in `monday.txt`, so don't open that first. The score lists the characters you missed most and what you wrote for them. Copy 90% of a lesson of at least 50 characters and the next one adds a character. Extra characters count against you.

`--kind` also takes `words`, `calls`, `exchanges` (contest exchanges with a serial number) and `message` (a numbered message whose check counts its words). The last three use the whole alphabet. `--text FILE` sends your own text, with prosigns written like `<SK>`. All callsigns are made up.

To practice sending, record your key's sidetone and score the recording: `fathom practice score answer.txt sending.wav`. The decoder copies it, so a decoder mistake counts too.

## Sending CW

In the desktop app, **Send CW** opens a panel under the header. Press **Allow transmitting**, type, and press Enter. F1 to F6 send saved texts, in which `{CALL}` is the selected station and `{MYCALL}` your call. While transmitting is allowed, it also sends the CW messages that other Fathom apps ask for. **Set up** chooses the sound output, level, tone and time limit. When the station has several radios it also lists them: sending, spots and picked contacts use the one you choose, and another one is never keyed in its place. It cannot be changed while transmitting is allowed. Each time the panel opens, transmitting is not allowed until you press the button again. Esc or **Stop** ends a message at once; so does closing the panel or the app. A listener's web page has the same panel, but only for a device you [let in and allow to send](#sending-from-a-listeners-page).

It follows the same rules as the command line, and needs the same station service and radio setup:

`fathom send` sends what you type, and the CW messages that other Fathom apps ask for, such as FathomLogger's F1 to F8. It needs `fathom-stationd` running as the radio's owner, with transmit allowed there. At the start messages are only shown. Nothing is transmitted until you type `/arm` to allow it, or start it with `--arm`.

```bash
fathom send --audio-out "USB Audio CODEC" --wpm 22
```

The message goes out as a keyed tone through the sound card while the station holds push-to-talk, so set the radio to USB with the sound card as its audio input. The signal is `--pitch-hz` (600) above the dial. Set `--level` so the ALC barely moves, because an overdriven tone is wide.

To key the radio's own CW instead, wire a control line of a serial port to its key jack through a transistor or an opto-coupler, and set the radio to CW:

```bash
fathom send --key-port /dev/ttyUSB1 --key-line dtr --wpm 28
```

A raised line closes the key. `--key-line` is `dtr` or `rts`, and the other line stays down. In the desktop app, choose the port under **Set up**, **Key jack**; for the listener's page, set `key_port` and `key_line` under `[send]`. The station still switches the radio to transmit around each message, so `--ptt-lead-ms` and `--ptt-tail-ms` count here too.

- Use a port, or an adapter, with nothing else on it: not the one that controls the radio or that holds push-to-talk.
- Most systems raise both lines for a moment when a port is opened, which is when you arm. Do that the first time with the radio's break-in off or into a dummy load.
- The key opens before the radio is unkeyed, when a message ends early, and when the app closes or crashes. By itself it opens after 1.5 seconds, longer than any dash, and then the message ends and transmitting is turned off.
- The timing comes from the computer's clock. An element is never cut short, but a busy computer can stretch one.

- Enter on an empty line, or `/stop`, stops at once and drops everything waiting. `/disarm` also stops. So does Ctrl+C.
- The app that asked for a message can stop it, as FathomLogger does with Esc. It hears when the message begins, ends, or is refused, for instance because transmitting is not allowed. FathomLogger repeats a CQ only after that word.
- The transmitter is keyed once for each message. Messages longer than `--max-tx-s` (60) are refused before keying.
- If the station, its lease or the sound card goes away, the message ends. It is never resumed or sent again.
- Prosigns are written like `<SK>`. `/wpm 25` changes the speed, also of the message being sent, from its next character on. A slower speed waits for the next message when it would take longer than the transmitter was asked for.
- The app that asked for a message can correct it while it waits or is sent, such as FathomLogger when you finish typing a call. What went out already must be the start of the new text, and the new text must fit into the time the transmitter was asked for: up to about a second and a half longer. Otherwise the message goes on as it was.

This has been tested with a simulated station only. Try it into a dummy load first.

## Desktop app (macOS, Windows and Linux)

The desktop app is the web UI in a native window. The macOS, Windows and Linux builds run the same page. A sound card that the app reads itself is decoded in native code on one thread per core less one, so a crowded band does not fall behind; the waterfall, recordings and the webview's own microphone capture still run as WebAssembly. On Linux the window uses WebKitGTK and installs from a `.deb` on Debian and Ubuntu or an `.rpm` on Fedora 45 and openSUSE Tumbleweed. On other distributions, such as Arch Linux, [build it](#desktop-app) with `./scripts/build-desktop.sh --no-bundle`. The desktop app opens no web port; nothing on the network can load the page. The window size and position are restored on the next launch.

**Going offline.** **Stay offline**, under Settings → System in the desktop app, pauses PSK Reporter and the check for updates at once, and is kept for the next start. Spots that wait to be reported are dropped. What was on stays chosen. Everything else goes on.

**Its folders.** **Open log folder** and **Open settings folder**, under Settings → System in the desktop app, show this window's own folders in the file manager.

**New versions.** Under Settings → System, **Check for updates once a day** is off at first. With it on, the app asks fathomradio.com for the list of versions and says when a newer one is out. **Download** gets it and checks its signature, and **Install and restart** closes the app and opens the new version. It is refused while transmitting is allowed. This works for the Debian package, and is built but untried for the RPM package, Windows and macOS. Other copies open the page of the version. Older versions are listed for going back by hand. No version is published yet and the app has no public key, so for now it installs nothing: [what is missing](https://github.com/fathomradio/fathom/blob/main/docs/updates.md).

**Several windows at once.** `fathom-desktop --instance "40 m"` opens a second window beside the first, for another receiver. The name has 1 to 24 letters, digits, spaces, `-` or `_`. Each has its own settings, radio and log file. Give the second one another [spot port](#telnet-spot-port), since two cannot listen on `7300`. Starting the same name again, or the usual window again, brings the one that runs to the front.

**A picture of the window.** `Ctrl+Shift+S` copies a picture of the window and asks where to save it. Nothing else on the screen is in it. It works on Linux; Windows and macOS follow.

**Radio.** The **Radio** button picks a rig from the presets (rigctld, Kenwood over TCP or serial, Hamlib including Flex model 2036, flrig, or none), tests the link, and saves it to `~/.config/fathom/cat.toml`. `FATHOM_CAT` overrides the saved link. With no link, a click copies the frequency instead.

**Any Hamlib radio, without running rigctld yourself.** Pick **Any Hamlib radio (FathomCW runs rigctld)** in the Radio panel. The model list comes from the installed Hamlib (`rigctld -l`, or the library when no rigctld is found), so every radio that Hamlib version supports is there; search it by maker, model or number, and each model shows Hamlib's own rating (Stable, Beta, Alpha). Choose **Serial or USB** (a radio with a USB cable shows up as a serial port: `COM3`, `/dev/ttyUSB0`, `/dev/cu.usbserial…`) or **Network (LAN)** for a radio at `host:port`. Baud rate, data and stop bits, handshake, DTR and RTS, the Icom CI-V address, and free-form extra Hamlib settings (`name=value`, passed as `--set-conf`) are passed to rigctld as they are. DTR and RTS follow the radio's Hamlib driver unless you set them: some radios ignore CAT while RTS is off, and some cables key the transmitter while DTR or RTS is on, so choose **Off** for such a cable, **On** for an interface powered from DTR or RTS, or **Unset** to leave them as the port opens them. **Start rigctld and connect** first checks the listen address (default `127.0.0.1:4532`): if a rigctld already answers there, FathomCW uses it and starts nothing. Otherwise it starts rigctld, shows its state and last messages, restarts it with backoff if it stops, and says plainly when rigctld is not installed, the serial port is busy or in use by another program, or the radio is not responding. FathomCW stops only a rigctld it started: on exit, on **Stop**, or when another radio (or none) is applied. It is off until you choose it, and the settings are saved in `~/.config/fathom/rigctld.json`. The page can start no other program: the shell only runs an executable named `rigctld`.

Where rigctld comes from: on Linux, the system's (`libhamlib-utils` on Debian and Ubuntu, `hamlib` elsewhere; the `.deb` recommends it). On Windows, the installer ships the official Hamlib 4.7.2 `rigctld.exe` beside `FathomCW.exe`, with Hamlib's license files and source pointer in `licenses/hamlib`. On macOS, install Hamlib (`brew install hamlib`). In every case the **rigctld program** field (or `FATHOM_RIGCTLD`) picks another copy.

**Radio mode.** Spots and click-to-tune follow the radio's mode: CW and CWR use the carrier dial; USB, LSB and their data modes (PKTUSB, PKTLSB) the suppressed carrier; RTTY counts as LSB and RTTYR as USB; AM and FM as USB. A mode FathomCW has no rule for is treated as USB, and the header and the Radio panel say so.

**Audio input.** The desktop app reads the sound card itself instead of through the web page, so I/Q stays true stereo and the card runs at the rate you pick: WASAPI on Windows, Core Audio on macOS. On Linux it goes PipeWire first: when PipeWire runs, its sources are listed (every source the desktop routes, virtual cables and SDR program outputs included), and they also cover PulseAudio and JACK programs. Without PipeWire, a PulseAudio server's sources (monitors included) and a running JACK server's input are listed instead; FathomCW's JACK input joins the system capture ports and can be patched to any other port. Each card is also listed directly through ALSA, marked "(direct)", for when no sound server runs. Every input says which of these it uses, and the system default follows the preferred server. The Rate menu lists only the rates the card or the system allows. On Windows that is the rate set in Sound settings for the device (its Properties, Advanced, Default Format); PipeWire offers the rates in its `default.clock.allowed-rates`, PulseAudio resamples to any rate, and JACK runs at the server's rate. If the system lists no inputs, the app falls back to the page's own input.

**Live I/Q.** Set Format to I/Q (stereo) in the Live bar to read an SDR sound card or a radio's I/Q output (left I, right Q) instead of receiver audio. The waterfall then shows the whole sample-rate span, with stations on both sides of the dial, which is the centre. If the band looks mirrored, tick Swap I/Q. If a strong station leaves a fainter copy of itself on the other side of the centre, turn on Settings › Decoder › **I/Q balance**: it measures the gain and phase mismatch between I and Q and corrects it, for live input and I/Q recordings. Settings › Diagnostics shows the measured image rejection. It is off by default. For a listener on `rtl_tcp` or an I/Q stream, use `--iq-balance` or `iq_balance = true` in the config file.

**Play audio.** Press **Play audio** (or `L`) to hear one part of the band at your CW pitch, from receiver audio or I/Q alike. The audio filter is drawn on the waterfall as a box, brighter while it plays. Selecting a station (a click, a spot, or the station cards) moves the filter onto it and starts the audio, and the filter keeps up as the station drifts. Drag the filter to hear another part of the band: only the filter moves, never the radio, and it stays at the same frequency if the radio moves (on receiver audio it goes quiet if that takes it outside the audio). Set its width from 50 to 3000 Hz with the slider in the audio bar, by dragging either edge, with the mouse wheel over it, or with `Ctrl+↑` / `Ctrl+↓`. A station above the middle of the filter sounds higher than the pitch and one below it lower; on I/Q the mirror image is not heard. The audio is worked out only while it plays, and costs well under 1% of one core at 192 kHz. A recording that is playing is heard through a filter from 20 to 700 Hz wide (or Wide) on the selected station instead. With AGC ticked (the default) the station is levelled after the filter, so a loud neighbour cannot pull it down and loud and weak stations sound alike. The AGC looks 5 ms ahead so the first dit does not thump, holds its gain for a second through the gaps, then recovers slowly; selecting another station starts it afresh. It never adds more than 60 dB, so an empty band stays quiet. Untick AGC to hear the true levels.

**Several panels at once.** Off at first, in **Settings → Display → Layout**. The waterfall, the tuned station, the spots and the decoded text then each have a heading. Pull it to another part of the page, or choose a place there: left, middle, right, bottom, floating or **Own window**, for another screen. Such a window is still a part of FathomCW. Escape stops sending from there too, a right-click opens its menu on the main page, and the window closes with the app. After a start, press **Open it** once, because a window may not open by itself.

**In step with the other Fathom apps.** A station that you click is told to the other Fathom apps on this computer. With **Settings → Waterfall → Select the station I select in another Fathom app**, off at first, a station selected there is also selected here when it is copied. The radio does not move, and an unassisted entry hides it. The list on the station panel also says when a station of your watch list is heard, a recording is saved or the input is lost. It needs the desktop app and a station with API 1.43.

**Record.** While the input runs, Record saves it to a 24-bit WAV, stereo for I/Q. The file is named with the UTC time and the dial (`fathom-20261206-0612Z-7025.000kHz-iq.wav`), and a LIST/INFO chunk inside it carries the same facts as tags: `CALL` (your call, when set), `QTH` (your grid, when set), `QRG` (dial or I/Q centre in kHz), `CHAN` (`I/Q` or `audio`), plus `ICRD` and `ISFT`. Offline reads the tags first, so a renamed recording still reopens as I/Q on its dial. The desktop app writes it to the download folder and puts it on the list that all Fathom apps on this computer share. **Recordings** shows that list, and **Copy it** opens a sound file from it in Offline. **Play last** opens the newest recording in Offline; **Loop** repeats it and **Info** shows its format and tags. A recording stops at 400 MB, about 46 minutes of 48 kHz audio or 23 minutes of I/Q.

**Decode again.** While the input runs, FathomCW keeps the last 2 minutes of it in memory (0, 2, 5 or 10 minutes, at most 200 MB, so a wide I/Q input keeps less). **Decode again** decodes the last 30 seconds or more while Live carries on, with the normal detector or one that opens weaker signals. If you retuned in between, each part keeps its own time and dial. Results stay in their window, marked as a replay, and are never spotted, reported or sent. Stopping the input or closing the page forgets the audio.

**Filter** beside a line in Decode again decodes that one signal once more, through a filter 30, 50, 80, 120 or 200 Hz wide with steep sides, and shows the new copy under the first. Try a narrow one when a neighbour gets into the copy, and a wide one for fast sending or a signal that drifts. The decoder has already tried several widths by itself, so the first copy is often the best. Automatic takes the second copy away. For this the window keeps the audio it copied until you close it or decode again.

**Keying** beside a line in Decode again shows how evenly that station is keyed: its last key-downs as bars, and the length and spread of dits, dahs and gaps, counted in its own dits. It covers the last 30 seconds and changes nothing in the copy. From that it guesses the way of sending: a computer or keyer memory, an electronic keyer spaced by hand, a semi-automatic key, or a straight key, and names what stands out, such as long dahs. It says unclear when too little was heard or noise blurs it. A very steady hand can pass for a keyer.

**Conversation** puts both sides of a contact in order of time, one turn below the other. It is beside a line in Decode again, and under the selected station when a recording is open. Two stations on one frequency are told apart by who signs with DE. Two on different frequencies, as when working split, are joined when one sends the other's call. A turn without a call shows its station with a question mark, because only the order says whose it was.

A listener keeps its own input for its page: 2 minutes by default with `--browser`, set with `--keep-minutes N` or `keep_minutes = N` (0 to 10), in at most 64 MB. That is about 7 minutes of 24 kHz I/Q or under a minute of 192 kHz. With several `--iq-stream` bands they share the 64 MB, and Decode again covers them all. The page fetches the audio and decodes it itself, so the listener's own decoding is not slowed. A page on another computer needs the API token for it. The buffer lives in memory only and is forgotten when the input reconnects or the listener stops. `GET /api/health` reports it under `recent`.

**Send to Logger.** In Live mode, Send to Logger on the selected station, or in the right-click menu of a spot or trace, opens that station in FathomLogger with its frequency, time and copy. You review and save it there; FathomCW logs nothing and the radio does not move. It needs `fathom-stationd` and FathomLogger running on the same computer as the desktop app or the listener. A recording or a replay cannot be sent.

**Spot port.** The telnet spot port runs inside the app on `127.0.0.1:7300` whenever the app is open. See [Telnet spot port](#telnet-spot-port).

**Microphone access on macOS.** `src-tauri/Info.plist` supplies `NSMicrophoneUsageDescription`, and `src-tauri/Entitlements.plist` grants `com.apple.security.device.audio-input` so a hardened-runtime build can open the input.

## Linux and Raspberry Pi listener

```bash
sudo apt-get install -y libhamlib-dev pkg-config libasound2-dev
./scripts/build-wasm.sh
cd web && npm run foundation && npm ci && npm run build && cd ..
cargo build -p fathom-server --release
sudo cp target/release/fathom /usr/local/bin/fathom
sudo cp packaging/fathom.toml /etc/fathom.toml
fathom serve --config /etc/fathom.toml
```

On a Linux machine with a screen, use the [desktop app](#desktop-app-macos-windows-and-linux) instead. The listener is for a Pi or a shack computer with no monitor.

`fathom serve` with no flags also reads `/etc/fathom.toml` when that file exists. Every command-line flag overrides the same key in the file. The keys match the flags (`dial_khz`, `audio`, `cat`, `api_token`, and kebab-case aliases such as `dial-khz`).

**Browser access is off by default.** The listener then opens only the telnet spot port (7300) and no HTTP port. To use the page from a web browser, turn it on with `--browser` or `browser = true` in the config file (`--browser false` overrides the file). FathomCW then serves the page, `/ws` and the HTTP API on `http` (default `127.0.0.1:8787`).

With browser access on, open `http://<host>:8787`. The page follows `/ws`, so `--audio` and `--rtl-tcp` paint a live waterfall, the carriers, and the spots. Spots are also served on telnet port 7300.

### Sound card

```bash
fathom serve --audio --browser --web web/dist --dial-khz 7000
# or a named device (a substring is enough):
fathom serve --audio --audio-device "USB Audio CODEC" --browser --web web/dist
```

The Live page has an Input menu. In a browser or the desktop window it lists the sound cards and turns off echo cancellation, noise suppression, and auto gain so they do not distort CW. The choice is remembered, and if the input disappears the page reopens it when it returns.

When the page is served by `fathom serve`, that menu lists `GET /api/devices` instead. Choosing one calls `POST /api/audio/device` with `{"device":"USB Audio CODEC"}` (an empty `device` is the default input) and the listener moves to that sound card without a restart. `/api/session` reports the open device as `audioDevice`. A listener that is reading stdin or `rtl_tcp` refuses the switch.

Any other program can pipe signed 16-bit mono PCM:

```bash
arecord -q -f S16_LE -c 1 -r 8000 | fathom serve --raw-s16 --sample-rate 8000 --browser --web web/dist
```

### CAT

A receiver is a CAT address plus an audio device. FathomCW is not tied to any one radio program; it speaks these dialects:

| Link | Use it for |
| --- | --- |
| `rigctld:127.0.0.1:4532` | `rigctld` and any other NET rigctl port |
| `hamlib:2036@127.0.0.1:7809` | TCP CAT ports that emulate a Flex 6xxx (Hamlib model 2036) |
| `kenwood:127.0.0.1:5001` | Kenwood TS-2000 sentences, emulated by many SDR programs and loggers |
| `hamlib:3073@/dev/ttyUSB0,115200` | A serial rig via Hamlib (3073 is an IC-7300; `1` is the dummy rig) |
| `flrig:127.0.0.1:12345` | flrig's XML-RPC server (12345 is its default port) |

```bash
fathom serve --cat 'rigctld:127.0.0.1:4532' --audio --audio-device "USB Audio CODEC" --browser --web web/dist
```

**Managed rigctld.** `--start-rigctld` (or `start_rigctld = true`) starts and supervises a rigctld with the config file's `[rigctld]` table, and points CAT at it when `cat` is not set. `--rigctld-model`, `--rigctld-device`, `--rigctld-baud` and `--rigctld-path` override the table. If a rigctld already answers on the listen address, the listener uses it and starts nothing; one it started is stopped when the listener stops. `fathom rig-models icom` lists the installed Hamlib's models. `GET /api/health` includes the managed rigctld's state and last messages.

```toml
start_rigctld = true

[rigctld]
model = 3073              # fathom rig-models lists the numbers
device = "/dev/ttyUSB0"   # or "COM3", or "192.168.1.20:50001" for a radio on the LAN
baud = 115200             # 0 or absent: the model's default
civaddr = "0x94"          # Icom only
# data_bits = 8
# stop_bits = 1
# handshake = "None"      # None, XONXOFF, Hardware
# dtr = "OFF"            # OFF (the default on serial), ON, or Unset
# rts = "OFF"
# extra = "post_write_delay=10"
# listen = "127.0.0.1:4532"
# path = "/usr/bin/rigctld"
```

**Test connection** reads the frequency and mode. **Apply** switches CAT without a restart and writes `cat` in the config file. The dial box follows the VFO while CAT is connected, and the dial and mode are read about once a second. A click, a spot, `POST /api/rig/qsy`, and `SKIMMER/QSY` set the VFO with the configured pitch offset. While CAT is connected, the RIT box is a local offset and does not move the VFO.

If the rig is off at startup, or the connection drops, FathomCW keeps running and reconnects with backoff. Connection attempts run on a background thread with a short timeout, so a closed port cannot freeze the window, the audio, or the waterfall. `GET /api/health` reports the source, the sound card, CAT (`off`, `reconnecting`, or `connected`), telnet, and how long ago the last sample arrived. `GET /api/rig` is the same CAT snapshot, and `POST /api/rig/frequency` with `{"frequencyHz": 14025000}` moves the VFO.

**Decoder threads.** The listener, like the desktop app with a sound card it reads itself, decodes on a pool of worker threads, one per core less one by default (three on a Raspberry Pi 5), so audio input and the rest of the program keep a core. `--decode-workers N` (or `decode_workers = N`) sets the count; `0` is the default. The spectrogram, the detector, the loud-carrier take-out and every channel's reads are spread over the pool, and the results are put back in order, so the copy and spots are the same for any count. `GET /api/health` reports the decoder under `decoder`: `workers`, `channels`, `blockMs`, `blockMsAvg` and `blockMsPeak` (time to decode the last block of queued audio, its recent average, and the slowest block in about the last ten seconds, which is a rescan), `blockSec` (audio in that block), `load` (decode time over audio time; above 1.0 the decoder cannot keep up), `behindSec` and `droppedSec`. On Linux, `memory` gives the listener's resident memory now and at its peak (`rssMb`, `peakRssMb`). Each worker decodes its own channel at the same moment, so the peak grows with the worker count: about 9 MB per worker on an 8 kHz passband, around 50 MB at 3 workers and 90 MB at 7. Between rescans the listener sits near 20 MB. The desktop app and the browser page decode in WebAssembly on one thread.

**Spot frequency.** A spot is not simply the dial plus the audio tone. It uses the sidetone (default 600 Hz, `--pitch-hz`), the sideband (`--sideband cw|cw-r|usb|lsb|auto`), and how the radio reports its dial (`--dial-reference auto|carrier|suppressed`). Auto treats CW and CW-R as a carrier dial (Kenwood, Icom, Yaesu, and Hamlib's Flex 6xxx model) and USB and LSB as a suppressed-carrier dial. A radio that reports the BFO while in CW needs `--dial-reference suppressed`. I/Q and `rtl_tcp` spots are the centre plus the baseband offset. Published spots are rounded to 0.1 kHz, and the same numbers go to the spot list, the telnet port, and the page.

**Click-to-tune.** Click a waterfall trace, the spectrum, or a spot row to QSY. The dial is a row of digits: turn the wheel over one, click its top or bottom half (or tap it on a touch screen), or focus it and use the arrow and number keys, to tune by that digit; with no radio connected, double-click it to type a frequency. Shift-click centres the waterfall zoom on that frequency without tuning. Arrow keys nudge 10 Hz, and Shift-arrow 50 Hz.

### rtl_tcp

```bash
rtl_tcp -a 127.0.0.1 -p 1234
fathom serve --rtl-tcp 127.0.0.1:1234 --center-hz 14025000 --rtl-rate 240000 --browser --web web/dist
```

The default centre is 14.025 MHz, in the 20 m CW segment. `--rtl-gain`, `--rtl-agc`, `--rtl-direct` (0 off, 1 I, 2 Q), and `--rtl-ppm` set the tuner; direct sampling defaults to the Q branch. The same controls are on the Live bar and in the config file. `--rtl-width` (or `rtl_width`) says how many kHz around the centre are copied, from 24, which is the default, to 192. The dongle has to be read at least that fast (`--rtl-rate`). A wider part takes more of the processor. The filter weakens signals in the outer 14%. If the connection drops, FathomCW reconnects with the same backoff as CAT.

### I/Q streams and several bands

FathomCW can copy the I/Q that another Fathom program receives on the same computer. [FathomSDR](https://github.com/fathomradio/fathomsdr) offers it with `fathomsdr serve`.

```bash
fathom serve --iq-stream 127.0.0.1:7312 --browser --web web/dist
fathom serve --iq-stream 127.0.0.1:7312@7030 --iq-stream 127.0.0.1:7312@10110/48 --iq-stream 127.0.0.1:7313
```

- The name of a stream can stand in place of `ADDRESS`, as in `--iq-stream "40 m@7030"`. `fathomsdr serve --as "40 m"` gives it, or `fathomsdr radios` for several receivers at once, and the station panel lists the names. A source may then come back at another port and is found again.
- `ADDRESS` copies the whole stream, up to 192 kHz around its centre, and follows the centre when the receiver retunes.
- `ADDRESS@KHZ` copies 24 kHz around that frequency, and `ADDRESS@KHZ/WIDTH` a width from 24 to 192 kHz. The slice stays where it is when the receiver retunes, and waits while the receiver is out of reach.

Give `--iq-stream` up to eight times to skim several bands, from separate receivers or from slices of one. Each band has its own decoder and confirms its own copies. All their spots go to the one telnet port, each on its own frequency. Where bands overlap, a station is sent once. The page's waterfall shows the first band and lists spots from all of them. Under it is a small live waterfall for each of the other bands with the calls copied there; click one to show it in full, or switch them off with **Other bands**. You can also choose the band under **Show** above the waterfall; the choice holds for every page of this listener until it restarts, and all bands are still copied. `--decode-workers` is shared between the bands.

In the config file, use `iq_stream = ["127.0.0.1:7312@7030"]`. If a source goes away, its band reconnects on its own with the same backoff as CAT. `/api/health` lists each band under `bands`, with its state, frequency, spots and decoding cost.

While a receiver says that it is overloaded, the page shows a warning with the frequency, up to 5 seconds longer. A radio read over `tci://` and a dongle do not tell.

Streams are read from this computer only. FathomCW says once what it wants to receive and then only listens: it cannot tune or key the other program's radio.

A network radio or SDR program that speaks TCI gives its I/Q directly. Name it with `tci://`, its address, and after `/` the number of its receiver, which is 0 unless given:

```bash
fathom serve --iq-stream tci://192.168.1.20:40001 --radio-spots --browser --web web/dist
fathom serve --iq-stream tci://127.0.0.1:40001/0@7030 --iq-stream tci://127.0.0.1:40001/1
```

- The radio must be on this computer or a private network, because TCI has no password. Turn TCI on in the radio's settings, where the port is shown too.
- FathomCW asks for I/Q at 192 kHz and follows the receiver's centre. It leaves out what is received while the radio transmits.
- `--radio-spots` (or `radio_spots = true`) shows confirmed spots on the radio's own display. It is off by default.
- TCI can also tune and transmit. FathomCW sends only the I/Q sample rate, the start of the I/Q, and spots.

Several dongles can feed one listener, each on its own band. Start `rtl_tcp` once for each, with its own `-d` and `-p`, and name them with `rtl_tcp://`:

```bash
fathom serve --iq-stream rtl_tcp://127.0.0.1:1234@7030 --iq-stream rtl_tcp://127.0.0.1:1235@14030/96
```

Each dongle is tuned to the frequency after `@` and copies one band. `--rtl-rate`, `--rtl-gain`, `--rtl-agc`, `--rtl-direct` and `--rtl-ppm` hold for all of them. The dongle must be on this computer or a private network. For a second radio on a sound card, run a second listener with its own ports.

Other receivers on this computer, such as an Airspy, a HackRF or an SDRplay, are read through [SoapySDR](https://github.com/pothosware/SoapySDR/wiki) and the driver it has for them. It is a C++ library, so FathomCW is built with it only when you ask. On Debian and Ubuntu:

```bash
sudo apt install libsoapysdr-dev soapysdr-module-airspy soapysdr-module-hackrf
cargo build --release -p fathom-server --features soapy
fathom receivers
fathom serve --iq-stream soapy://driver=airspy,serial=SERIAL@7030/96 --browser --web web/dist
```

- `fathom receivers` lists what is plugged in, under the name that `--iq-stream` takes. The serial number finds the same receiver on another USB port. With only one, `soapy://@7030` is enough.
- Each receiver copies one band, and can stand beside the other kinds of `--iq-stream`. It is tuned a quarter of its rate above the band when there is room, because many receivers make a signal of their own at their centre.
- After the name, separated by commas, can come `gain=DB`, `ppm=N` where the driver can correct the oscillator, `antenna=NAME`, and `rate=HZ`. Without `gain` the receiver sets its own, if it can. Without `rate` it runs at the lowest rate that suits the band, since a faster one takes more of the processor. Cutting the band out takes about 2% of one core at 2,500,000 samples a second and 5% at 10,000,000, on a cloud computer. The driver and the decoding come on top.
- An overload is shown on the page. Samples that the driver loses are marked, and a receiver that was unplugged is opened again when it is back.
- Only receiving is ever asked of a device, also when it can transmit.

To copy several bands from one wide receiver, to switch on a voltage for an antenna amplifier, or for a converter before the receiver, use `fathomsdr serve` and read its stream. Tried so far only with a made-up receiver, on Linux.

A [KiwiSDR](http://kiwisdr.com) is a shortwave receiver that is reached over the network. Name it with `kiwi://` and the frequency:

```bash
fathom serve --iq-stream kiwi://192.168.1.9@7030 --browser --web web/dist
```

- It gives 12 kHz around the frequency after `@`, from one of its channels. The port is 8073 unless you add one, as in `kiwi://HOST:8074@7030`.
- `kiwi://HOST,gain=50@7030` sets the gain, from 0 to 120 dB. Without it the receiver sets its own.
- A password goes into the environment variable `FATHOM_KIWI_PASSWORD`. It is not shown, but the connection has no encryption.
- One on this computer or your own network is opened again when the connection ends. One on the internet is not. The page says why it stopped, and it stays so until you start FathomCW again.

Many KiwiSDRs are open to the public, and each belongs to somebody. A listener that runs all day belongs on a receiver of your own. For another one, look at its own page first and keep to what it says. FathomCW appears there as `FathomCW`. Tried so far only with a made-up receiver.

**Waterfall lines for another program.** `--spectrum-udp 127.0.0.1:7340` (or `spectrum_udp = "127.0.0.1:7340"`) sends each line of the listener's waterfall as one UDP datagram. The address has to be on this computer or a private network, because the datagrams are not encrypted. It is off by default, and nothing is read back. With several bands it carries the one the page draws. All numbers are little-endian:

| Bytes | Type | What |
| --- | --- | --- |
| 0-3 | text | `FSPC` |
| 4 | u8 | Version, `1` |
| 5 | u8 | `1` for I/Q, where frequencies count from the center, `0` for audio |
| 6-7 | u16 | Number of bins, up to 1024 |
| 8-15 | u64 | When it was sent, in milliseconds of UTC |
| 16-23 | f64 | The radio's dial or center, in Hz |
| 24-27 | f32 | Lower edge of the first bin, in Hz of the audio or from the center |
| 28-31 | f32 | Width of a bin, in Hz |
| 32-35 | f32 | dBFS of a bin with the value 0 |
| 36-39 | f32 | dB for each step above it |
| 40- | u8 | One value for each bin, from the lowest frequency up |

### Start at boot

The listener can start at boot, even while the radio is still off.

```bash
sudo cp packaging/fathom.toml /etc/fathom.toml
sudo cp packaging/fathom.service /etc/systemd/system/fathom.service
sudo systemctl daemon-reload
sudo systemctl enable --now fathom
```

Edit `/etc/fathom.toml` for the callsign, `browser = true` if you want the page, the audio device, and the CAT link. `systemctl status fathom` shows the journal; CAT reports `reconnecting` until the rig answers.

### Letting in a phone or tablet

`--pair` serves the page over TLS at one private address of this computer, to devices you let in one by one. It is off by default and works with or without `--browser`.

```bash
fathom serve --audio --web web/dist --pair 192.168.1.20:8788
fathom devices add
```

Run `fathom devices` on the listener's computer as the same user. `add` shows a one-time code, a QR code and the certificate's fingerprint. Open the address on the device. Its browser warns about the certificate, because no authority vouches for it: check that its SHA-256 is the fingerprint shown, then type the code. `add` then asks whether to let the device in, and whether it may send CW.

- A device you let in can look at the page. Changing the radio from it needs the [API token](#api-access), as from any other computer.
- `fathom devices list` shows the devices. `remove` takes one out and closes its connections at once.
- `--pair` takes private addresses only. If the address goes away, every connection closes. `fathom devices open` opens it again.
- The devices and the key are kept in `--pair-dir`, by default `fathom/listener` in your data folder. A service that runs as another user needs `pair_dir` in its config file.

### Sending from a listener's page

A device can send CW only after `fathom devices allow-send NAME`, or yes to that question in `add`. Its page then shows **Send CW**, which works like the panel in the desktop app and always starts with transmitting not allowed. It needs `fathom-stationd` on the listener's computer with transmit allowed, and the radio set up as for [`fathom send`](#sending-cw).

The `[send]` section of the config file sets the sound output, level, tone and time limits. The page can change only the speed and the texts.

- One page at a time may transmit. It sends only its own texts, not what other Fathom apps ask for.
- The listener does all the timing. A page it has not heard from for 3 seconds is stopped at once and may no longer transmit. The message is never resumed, also when the page comes back.
- Closing or reloading the page, `fathom devices no-send NAME` and `fathom devices stop` also stop at once.
- The plain HTTP port has no way to send, with or without the API token.

A phone stops a page in the background, so a locked screen ends sending too. Try it into a dummy load first.

### API access

The HTTP API does not send `Access-Control-Allow-Origin`, so a page on another site cannot call it. The browser UI is served by FathomCW itself and is same-origin.

The API exists only with browser access on. Bind `127.0.0.1` and nothing off the machine can connect. Bind `0.0.0.0` (as the sample config does) and a mutating request from another host must send the token from `api_token` or `--api-token`, in the `x-api-token` header or as `Authorization: Bearer`. Clients on the same machine do not need the token. In a browser on another machine, set `localStorage.fathom.apiToken` to that value before using click-to-tune. `GET` routes, including `/api/health` and `/ws`, stay open so the waterfall still loads.

## Telnet spot port

Both the listener and the desktop app serve a local telnet spot port on 7300 in the standard `DX de` skimmer format. Port 7300 stays on your network: FathomCW does not connect to any public spotting network or cluster, and it does not forward spots.

```
DX de N0CALL-#:   7000.4  W1AMXY          24 dB  18 WPM CQ        VALID 1730Z
```

Columns follow the fixed layout loggers expect: spotter from column 7 up to `:`, frequency in 17–24, call in 27–38, comment in 40–69, time in 71–74.

**Connecting a logger.** In your logger's telnet cluster list, add `127.0.0.1:7300` (or the address of the listener) and log in with your callsign. Spots from this port carry the `-#` skimmer mark. The session starts with:

```
Welcome to the Fathom telnet cluster port!
Fathom 0.1.0  spotter N0CALL-#
Please enter your callsign:
```

After the callsign the client gets `W1AMXY de FATHOM <date> <time>Z Fathom >`. Several clients can log in with SSIDs (`W1AMXY-1`, `W1AMXY-2`). A spot aggregator that sends `SKIMMER/SETT` gets `Callsign=`, `Grid=`, `QTH=`, `Soft=Fathom`, and the dial in reply.

**Desktop app.** Set your call under Settings → Station → Logger feed. When a Fathom Station on this computer keeps your callsign and grid, one button there takes them over; FathomCW never changes yours by itself. Your call is saved to `~/.config/fathom/spots.toml`. The status line there shows how many loggers are connected and how many spots went out. Each confirmed station is sent once every ten minutes, or again if it moves more than 1 kHz. To serve another computer on your network, set Port address to `0.0.0.0:7300` and set a password. `FATHOM_TELNET`, set before starting the app, fixes the address.

**Listener.** The spotter is `--call` plus `-#`. Set `--telnet-password` only if you also enter that password in the logger. `--grid` and `--qth` are reported by `SKIMMER/SETT` and can be left empty. The socket uses TCP keepalives.

**Spot quality.** A call is published, and marked confirmed in the spot list, after enough independent copies land within ±0.2 kHz. The default is 2 copies inside 10 minutes (`--copies 2 --confirm-secs 600 --confirm-khz 0.2`). Repeating the call in one transmission counts; decoding the same audio again does not. Unconfirmed decodes stay in the list, dimmed, and are not sent to port 7300. The log keeps 30 minutes and at most 500 lines; a new login is sent the last 10, and `SH/DX` can ask for more.

The comment carries SNR, WPM, an activity tag, and a quality tag. The activity tag is `CQ` for a station calling CQ or TEST, `DE` for a station answering someone (`K1AMXT DE N7AXZR`), `DX` when the copy has `DX` but no CQ, and `BEACON` or `NCDXF` for beacons. Whatever the station sent last wins. The quality tag is one of:

| Tag | When it is sent |
| --- | --- |
| `VALID` | The call met the copy count, or it is in Master.scp, and it is still on its frequency |
| `BUSTED` | A one-character miss of a call already confirmed on that frequency |
| `QSY` | A confirmed call showed up again farther away than `--confirm-khz` |

`VALID` and `QSY` are sent by default. `BUSTED` is held back until the client asks for it.

**Commands** (any case):

| Command | What it does |
| --- | --- |
| `SH/DX` or `SH/DX 10` | Replay the latest spots this client is allowed to see |
| `SET/SKIMMERQUALITY VALID` | Only `VALID` spots. Also `BUSTED`, `QSY`, `VALID,QSY`, or `ALL` |
| `SET/FILTER CQ` | Only spots tagged `CQ`. `SET/FILTER ALL` clears it |
| `SKIMMER/SETT` | Callsign, grid, QTH, version, dial, and band |
| `SKIMMER/QSY 14025.0` | Tunes the radio to that station through the app's CAT link |
| `SKIMMER/STATUS W1AMXY 14017.0 DUPE` | Colours that call on that band in the waterfall and spot list: `DUPE` (grey, struck out), `NEWCTY` or `BNDCTY` (new country, red), `NOTCFM` (worked, not confirmed, blue); any other code clears it. A logger's colour takes precedence over FathomCW's own contest marking |
| `SKIMMER/STOP`, `SKIMMER/START` | Hold spots back from every client, then release them. Decoding keeps running |
| `SKIMMER/AUDIOIF`, `SKIMMER/LO_FREQ` | Acknowledged and ignored |
| `BYE` | Closes the session |

Clicking a call in FathomCW sends the skimmer `Clicked on` line to connected loggers, so a logger that supports it can put the call in its entry window.

### Local logger interoperability check

Use a disposable log with external uploads, rig control and transmit disabled.
Close any existing listener on port 7300 before starting the simulator. It uses
the same cluster server as CW with a simulated dial and no radio or audio input.

1. Run `cargo run -p fathom-telnet --example local_cluster` and wait for the ready line.
2. Connect a logger to `127.0.0.1:7300` with the fictional login `K1AMXT` and no password.
   For FathomLogger run `cargo run -p fathomlogger-cli -- telnet K1AMXT --practice` from its checkout.
3. Type `spot` in the simulator. Check W1AMXY, 7000.4 kHz and the current UTC minute.
   Type `spot` again to check duplicate handling. Use `status` to count connections.
4. Type `click` to send a skimmer click. Verify the entry fields. Logger practice
   verifies one in-memory record and exits. Reconnect to check that the recent
   spots replay and the previous click does not. The simulator sends nothing on a timer.
5. For a logger supporting skimmer tuning, send `SKIMMER/QSY 7000.4` only to this
   simulator. Check that its console reports 7000400 Hz. Type `quit` to stop.

For an automated run, build both binaries first. The example assumes sibling
checkouts with default Cargo target directories. On Windows append `.exe` to
both binary paths. The script starts and stops its own simulator.

```sh
cargo build -p fathom-telnet --example local_cluster
cargo build --manifest-path ../fathomlogger/Cargo.toml -p fathomlogger-cli
python3 scripts/check-local-telnet.py target/debug/examples/local_cluster ../fathomlogger/target/debug/fathomlogger
```

The script uses a separate socket for the simulated tuning check. The Logger
client is receive-only. For other clients record the application version, OS,
spot fields, click result and simulated dial response on issue #125.

### Logger contacts (desktop app)

**Unassisted entry.** Many contests count a CW decoder and spots as assistance. When you switch on **Unassisted** in FathomLogger, the desktop app hears it from the station and hides every spot, all copied text, the labels on the waterfall and the alerts. It sends no spot to the spot port, the station or PSK Reporter. The waterfall, listening and sending stay. When the logger stops, everything stays hidden until you press **Show them again**. A page in a browser and the command line listener do not know of the switch, so do not use them in such an entry.

Settings → Contest → **Logger contacts** listens for the UDP contact broadcasts (`<contactinfo>` packets) that many contest loggers send as they log, so spots are marked as dupes and new multipliers as you work stations. Point the logger's contact broadcast at the address shown (12060 is the usual port). It is off until you turn it on, and it only listens; nothing is sent.

### Master.scp

A Super Check Partial `MASTER.SCP` file is optional, and FathomCW never downloads one. Calls in the file confirm after `--master-copies` (default 1). Calls that are not in it still need `--copies`.

Put the file at `data/MASTER.SCP` to have the listener pick it up on startup, or pass the path:

```bash
fathom serve --master-scp data/MASTER.SCP --browser --web web/dist
```

`data/MASTER.SCP.example` shows the format. In the browser, use the Master.scp button and choose the file; it is kept in the browser's storage.

A call that is only one letter repeated (`E1EEEE`) is dropped. A one-character miss on the same frequency is folded into the likelier call (the one in Master.scp, otherwise the stronger copy) instead of spotting both. Two calls that are both in the file are left alone.

### PSK Reporter (off by default)

FathomCW never reports to PSK Reporter unless you turn it on. In the desktop app it is Settings → Station → PSK Reporter (your spot-port call plus a grid square). On the listener, pass `--psk-reporter --grid FN31` with a real `--call`, set `psk_reporter = true` in the config file, or turn it on from the page. When on, confirmed calls are sent as mode CW with frequency, SNR and time, in one datagram at most every five minutes; each call at most once per five minutes and once an hour on the same band. Busted calls are never sent. A settings backup does not carry this switch, so a restored computer starts with it off.

## Building from source

See [shared foundation setup](CONTRIBUTING.md#shared-foundation) for Git access and dependency pins.

Requires Rust (stable) and Node 22.

### Browser UI

```bash
sudo apt-get install -y libhamlib-dev pkg-config libasound2-dev libudev-dev   # Linux
cargo install wasm-bindgen-cli --version 0.2.130 --locked
rustup target add wasm32-unknown-unknown
./scripts/build-wasm.sh
cd web && npm run foundation && npm ci && npm run dev
```

The dev server is at <http://127.0.0.1:43117>. Choose **Offline**, then open or drop a recording.

### Desktop app

The desktop shell links libhamlib.

- **macOS:** `brew install hamlib pkg-config`.
- **Linux:** `sudo apt-get install -y libhamlib-dev pkg-config libasound2-dev libudev-dev libwebkit2gtk-4.1-dev libsoup-3.0-dev libjavascriptcoregtk-4.1-dev librsvg2-dev libayatana-appindicator3-dev libpipewire-0.3-dev libjack-jackd2-dev libclang-dev libssl-dev`. On Arch Linux, untried: `sudo pacman -S --needed base-devel rustup nodejs npm clang hamlib webkit2gtk-4.1 libayatana-appindicator librsvg alsa-lib pipewire pipewire-jack openssl`.
- **Windows:** download [hamlib-w64-4.7.2.zip](https://github.com/Hamlib/Hamlib/releases/download/4.7.2/hamlib-w64-4.7.2.zip) and extract it so `libhamlib-4.dll` is at `hamlib/hamlib-w64-4.7.2/bin/libhamlib-4.dll`. The NSIS installer copies every DLL in that folder and `rigctld.exe` next to `FathomCW.exe`, and Hamlib's license files into `licenses/hamlib`. `rigctld.exe` is GPL-2.0-or-later and runs as a separate program; a release that includes the installer must also carry the Hamlib 4.7.2 source archive (the Windows CI job uploads it as `hamlib-4.7.2-source`).

Then install the Tauri CLI and build:

```bash
cargo install tauri-cli --version "^2"
./scripts/build-wasm.sh
cd web && npm run foundation && npm ci
cd ../src-tauri
cargo tauri build
```

On macOS and Linux, `./scripts/build-desktop.sh` runs everything after the `cargo install` line, in order. Run it after every pull: `cargo tauri build` rebuilds the web UI but not the WASM decoder, so skipping `build-wasm.sh` ships the old decoder without an error. Arguments go to `cargo tauri build`, for example `./scripts/build-desktop.sh --bundles deb` or `--no-bundle` for the binary alone.

On Windows, `scripts\build-desktop.ps1` does the same, and also downloads the Hamlib zip (checked against `packaging/hamlib/sources.sha256`) and builds the `hamlib.lib` import library the linker needs, using `lib.exe` from Visual Studio Build Tools. It takes the same arguments, for example `scripts\build-desktop.ps1 --bundles nsis`. If PowerShell refuses to run scripts, use `powershell -ExecutionPolicy Bypass -File scripts\build-desktop.ps1`.

`cargo tauri dev` opens a window against the Vite dev server. Run `npm run build` in `web/` once before. Release bundles are written to `src-tauri/target/release/bundle/` (`.app` / `.dmg` on macOS, `.msi` / `.exe` on Windows, `.deb` / `.rpm` on Linux). Installers must be built on the matching OS. Release builds are not signed or notarized, so Windows and macOS warn when they are opened for the first time.

Whoever gets a package must be able to get its source. Commit, then run `scripts/source.sh OUT_DIR` and put the archive that it writes beside the packages. It holds this repository, the shared code and every Rust library, 70 MB or so. A release published on GitHub gets it by itself. The `licenses` folder of an installed package has the license texts.

The source of the Hamlib files in the Windows installer comes from `scripts/third-party-sources.sh OUT_DIR`. An AppImage is not built: it would hold libraries of the system that it was built on, such as WebKitGTK, and whoever gets it must be able to get their source too. The Debian and RPM packages use the libraries of the system they are installed on.

### Command line

```bash
fathom generate demo.wav
fathom decode demo.wav --dial-khz 7000 --call N0CALL
```

To try your own band, give each station's audio frequency, speed and text, and how far they stand above the noise:

```bash
fathom generate band.wav --station "600:20:CQ DE N0CALL N0CALL K" --station "1450:28:CQ TEST K1ABC" --snr 12
```

## Testing and benchmarks

See [Contributing](CONTRIBUTING.md#testing) for required PR checks and platform setup. After building, run the tests for each component from the repository root.

```bash
cargo test --workspace
(cd src-tauri && cargo test)
(cd web && node --experimental-strip-types --test *.test.ts)
scripts/check-example-calls.sh
```

Calls in code, tests and docs come from a fixed set of fictional examples in [`scripts/example-calls.txt`](scripts/example-calls.txt); the last command (also run in CI) fails on any other call-shaped word.

One of the core tests decodes a single 8 kHz recording with six stations on the air together:

| Audio | Speed | Fist | Station |
| --- | --- | --- | --- |
| 430 Hz | 12 WPM | straight key | W8IXAA |
| 880 Hz | 18 WPM | paddle | N7AXZR |
| 1340 Hz | 22 WPM | machine | W1AMXY |
| 1780 Hz | 27 WPM | paddle, slow fade | N7AMQX |
| 2240 Hz | 35 WPM | straight key | K8AXLR |
| 2720 Hz | 48 WPM | machine | K6AXSS |

Machine text must match at 95% of characters, a paddle at 85%, and a straight key at 80%. The faded paddle must still keep the word `DE`.

The decoder bench runs synthetic passbands and a set of public code-practice recordings. Results are in [`bench/decoder.md`](bench/decoder.md). SNR in the synthetic table is measured in a 500 Hz bandwidth.

```bash
scripts/fetch-practice.sh
cargo run --release -p fathom-server -- bench
cargo run --release -p fathom-server -- bench --cpu
cargo run --release -p fathom-server -- bench --practice
```

`scripts/fetch-practice.sh` downloads the files listed in `bench/practice/manifest.json`, checks their checksums, and stores them in `bench/cache` (not committed).

## Project layout

```
crates/fathom-core          decoder, fists, offline file loader, WAV, cluster lines
crates/fathomcw-rig         CAT: Hamlib, rigctld, Kenwood TS-2000, and flrig XML-RPC
crates/fathom-wasm          the decoder built for the browser
crates/fathom-server        the listener: HTTP UI, telnet spots, sound card, rtl_tcp, SoapySDR
crates/fathom-telnet        the telnet spot port shared by the listener and the desktop app
crates/fathomcw-pskreporter CW spots for the shared PSK Reporter uploader
crates/fathomcw-station     confirmed spots on the suite station bus, shared by the listener and the desktop app
web/                        the shared waterfall UI
src-tauri/                  the macOS and Windows desktop shell
```

The roadmap is in [`docs/ROADMAP.md`](docs/ROADMAP.md).

## License

The source is under the GNU General Public License, version 2 or later: [LICENSE](LICENSE). Built programs contain Apache-2.0 libraries and are distributed under version 3 or later. [NOTICE.md](NOTICE.md) has the copyright notice and the parts under other licenses. Hamlib is LGPL-2.1-or-later and is linked dynamically.
