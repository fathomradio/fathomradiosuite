# Audio over a private network

`fathom-netaudio` brings receive audio from another computer or a network receiver to the apps here, and sends a receive stream of this computer to others. It is a program of its own. It offers what it hears as an ordinary [receive stream](receive-streams.md), so an app that reads one needs nothing new. It also takes a sound input of this computer [to a radio on the network](#sound-for-a-radio-that-transmits), only while the station has that radio keyed. It cannot key or tune a radio itself.

**Nothing on the wire is encrypted, and nothing proves who the other end is.** Anyone on the network can listen, or send in the place of the sender. So both ends must be on this computer or a private network: `10.*`, `172.16.*` to `172.31.*`, `192.168.*`, `169.254.*`, `100.64.*` to `100.127.*`, or a group that begins with `239`. With IPv6 these are `::1`, addresses that begin with `fc`, `fd` or `fe80`, and groups from `ff01` to `ff05` and `ff11` to `ff15`. Any other address is refused. For a way over the internet, put a [private network](private-network.md) under it.

## RTP

Receive audio that a device sends to this computer:

```sh
fathom-netaudio receive --own 192.168.1.30:5004 --rate 48000 --channels 2 --channel 1
```

`--own` is this computer's address on the network to use, with the port the sender was told. `--from ADDRESS` hears one sender only. The apps then read the receive stream `127.0.0.1:7312`; `--stream` gives another place.

Send a receive stream, for example from FathomSDR, to one computer or to a group:

```sh
fathom-netaudio send --own 192.168.1.30 --to 239.255.1.2:5004 --name "Receiver one" --description one.sdp --announce
```

The description is a small text file that tells a receiver everything it must know. Here it is `receive --own ADDRESS --description one.sdp`. With `--announce`, others on the network can find the audio: `fathom-netaudio sessions --own ADDRESS` lists what is announced, and prints the command that receives it. The standard keeps announcements rare, so the first can take 7 minutes. Listing never starts to receive.

The audio is `L16`, 16-bit samples without compression, at any rate from 1000 to 384000 Hz and with up to 8 channels, of which one is taken. `--coding L24` receives or sends 24-bit samples, and `--coding L8` 8-bit ones. A description names its coding itself. One with a kind of audio that is not read is refused with the name of that kind.

### G.711

Telephone equipment, and some radios and gateways, use the two kinds of ITU-T G.711. They put a sample in 8 bits, with finer steps for quiet sound. `PCMU` is the µ-law of North America and Japan, and `PCMA` the A-law of most other countries:

```sh
fathom-netaudio receive --own 192.168.1.30:5004 --coding PCMU
fathom-netaudio send --own 192.168.1.30 --to 192.168.1.40:5004 --coding PCMA
```

- What is sent has 8000 samples a second, as that equipment expects. A faster receive stream is filtered and brought to that rate, so nothing above about 3.4 kHz is left. That is enough for speech and most narrow modes, and too little for a wide view of the band.
- The payload type is 0 for PCMU and 8 for PCMA, which are fixed by the standard. `--type` expects another one when receiving.
- Every sample gets a little noise that follows its loudness. For weak signals next to strong ones, `L16` is better.
- A telephone call is not set up. Both ends must know the address and the port.

### IPv6

Use the addresses in the same places, in brackets when a port follows: `--own [fd00::30]:5004`, `--to [fd00::40]:5004`. For a group, and for addresses that begin with `fe80`, the program must know which network is meant. Write its number after the address, such as `--own fd00::30%2`; on Linux its name works too: `%eth0`. `ip address` shows both. Both ends use IPv4, or both use IPv6.

Tried between two simulated Linux computers: RTP and VBAN to one address, both private (`fd`) and `fe80`, RTP to a group, and the list of announced sessions. Nothing was lost or changed. It has not been tried on a real network, Windows or macOS.

### Missing packets and clocks

- A packet that is next is passed on at once. When one is missing, the ones behind it wait 20 to 250 ms for it. The wait follows the jitter of the network and grows when a packet still came after it.
- One that never comes becomes silence of the same length, so a picture keeps its shape and a decoder its timing.
- Samples follow the sender's clock. None is added or left out because the clocks of the two computers differ. The difference is shown once a sender was heard for a minute.
- More than 2 seconds without audio is a new start, and the apps are told.
- One sender is heard at a time. Another can take over after 2 seconds of quiet.

Every minute, and sooner after a loss, the program prints how many packets came, how many were lost, the jitter and the wait. It also says when the sender's rate or payload type is not the expected one.

### When nothing is heard

After 10 seconds without audio the program says so. Check in this order:

1. The firewall of the receiving computer must let the UDP port in from the private network. Only the receiving side needs this. `sessions` and `--announce` need UDP port 9875 as well.
2. The sender must send to the address and port that are printed.
3. For a group, the switches between must pass groups on. Many wireless networks do not, or slowly. Sending to one address works there.

## VBAN

VBAN is the network audio of VB-Audio's programs, and other programs and small devices speak it too. A stream is known by its name and the address it comes from:

```sh
fathom-netaudio vban-streams --own 192.168.1.30
fathom-netaudio vban-receive --own 192.168.1.30 --name "Radio" --rate 48000 --channel 1
fathom-netaudio vban-send --own 192.168.1.30 --to 192.168.1.40 --name "Receiver one"
```

- The port is 6980 unless one follows the address, such as `192.168.1.30:6981`.
- `vban-streams` lists what comes to that port, with the name and the format of each stream.
- `vban-receive` takes one stream by its exact name, capitals included. `--from ADDRESS` hears one sender only. The name has up to 16 plain letters, digits and signs.
- The rate must be the one of the sender. When the rate, the name or the number of channels does not fit, the program says what comes instead. It passes nothing on that does not fit.
- A sender that is missing, or that stops, is reported after 10 seconds.
- Samples of 8, 16, 24 and 32 bits and both kinds of float are read, with up to 256 channels, of which one is taken. `--coding` chooses 8, 16 or 24 bits for sending, with one channel. The two compressed kinds of VB-Audio, and samples of 10 and 12 bits, are not read.
- VBAN packets are counted but carry no time. A lost packet becomes silence as long as a usual packet of that sender. When the sender's packets differ in length, that can be off by a few milliseconds. Where the timing must be exact, such as for a picture, RTP is better.
- Each stream that is received needs a port of its own. Give every sender another one.
- Serial data, text and the other parts of VBAN are not read or answered.

It was tried with packets made here after the description, and not yet with a program or device of another maker.

## Plain TCP

Some sound servers read or write samples over TCP with nothing around them. Neither side can tell the other the rate, the channels or the order of the octets, so both must be set alike:

```sh
fathom-netaudio tcp-receive --at 192.168.1.40:4711 --rate 48000 --channels 2
fathom-netaudio tcp-send --at 192.168.1.40:4711
```

Samples are signed 16-bit numbers with the lowest octet first, or the highest with `--big-endian`. `tcp-send` says which rate the server must expect. A lost connection is made again. What was heard meanwhile is left out.

Some servers connect by themselves. With `--wait`, `--at` is this computer's address, and the program waits there for one server at a time from this computer or a private network:

```sh
fathom-netaudio tcp-receive --wait --at 192.168.1.30:4711 --rate 48000 --channels 2
```

The firewall must then let that TCP port in.

## Two receivers in one sound input

Some radios give the main receiver on the left channel and the second one on the right. Each can be a stream with its own name, which any app can read:

```sh
fathom-netaudio inputs
fathom-netaudio channels --input "PulseAudio Sound Server" --left-as "Main" --right-as "Second" --rate 48000
```

`inputs` lists the sound inputs of this computer. One name is enough when only one channel is wanted. The two streams keep step, because they come from the same clock. A stereo sound of the network is split the same way: receive it twice, with `--channel 1` and `--channel 2`, when the sender sends to a group.

## Sound for a radio that transmits

A radio, or a computer beside it, may take its transmit audio from the network:

```sh
fathom-netaudio transmit --input NAME --own 192.168.1.30 --to 192.168.1.40:5004 --rate 48000
fathom-netaudio tcp-transmit --input NAME --at 192.168.1.40:4711 --rate 48000
```

- **The station decides when.** The sound leaves only while the [station](station-api.md) on this computer says that its one transmitter is keyed. Without a station, before the first key and after the last, nothing is sent. This program never asks for the transmitter, keys or unkeys. The station must be started with `--arm-tx` for any app to do so.
- What the input heard while the radio was not keyed is thrown away. It is not sent later.
- The input is the end of a virtual sound card that your app plays to. On Linux with PulseAudio, `pactl load-module module-null-sink sink_name=rig` makes one. Choose `rig` as the app's output, and start this program with `PULSE_SOURCE=rig.monitor` and `--input "PulseAudio Sound Server"`.
- Do not choose a microphone that hears the room or your speakers, or the monitor of the card that received audio plays on. That would go on the air. A receive stream cannot be chosen at all.
- With RTP it goes to one address, not to a group, and is not announced. `--coding` and `--type` set the coding and the payload type that the radio expects.
- The sound needs some time on its way. Set the time that your app waits between keying and its first sound so that the beginning is not cut, and let it stay keyed a little longer at the end. Try both into a dummy load.

Many radios with a network port use a protocol of their own maker. This does not speak those.

## Several at once

Run the program once for each stream and give each a name:

```
fathom-netaudio receive --own 192.168.1.30:5004 --rate 48000 --as "Receiver one"
fathom-netaudio receive --own 192.168.1.30:5006 --rate 48000 --as "Receiver two"
fathom-netaudio streams
```

The apps and the station panel list the names, so nobody has to remember ports. `send` and `tcp-send` take a name too: `--stream "Receiver two"`. See [receive streams](receive-streams.md#names).

## Standards

RTP is written from RFC 3550 and its audio profile RFC 3551, 24-bit audio from RFC 3190, G.711 from the [Recommendation](https://www.itu.int/rec/T-REC-G.711-198811-I/en) of 1988, VBAN from its [description](https://vb-audio.com/Voicemeeter/VBANProtocol_Specifications.pdf), revision 15, descriptions from RFC 8866, announcements from RFC 2974 and the groups from RFC 2365. For IPv6 the addresses are from RFC 4291, RFC 4193 and RFC 7346. Four things differ or are left out on purpose:

- Audio and announcements to a group are sent with a time to live of 1, so no router passes them on. RFC 2974 suggests 255 for announcements.
- There are no RTCP reports. A sender does not learn who listens.
- The end of a session is not announced.
- Treble that a sender raised first (`emphasis`) is not lowered again, so such audio sounds bright.
