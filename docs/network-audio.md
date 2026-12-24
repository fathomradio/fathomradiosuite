# Audio over a private network

`fathom-netaudio` brings receive audio from another computer or a network receiver to the apps here, and sends a receive stream of this computer to others. It is a program of its own. It offers what it hears as an ordinary [receive stream](receive-streams.md), so an app that reads one needs nothing new. It cannot key or tune a radio, and it never plays audio to one.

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

The audio is `L16`, 16-bit samples without compression, at any rate from 1000 to 384000 Hz and with up to 8 channels, of which one is taken. `--coding L24` receives or sends 24-bit samples, and `--coding L8` 8-bit ones. A description names its coding itself, and one with another kind of audio says which one it is. Compressed kinds such as PCMU and PCMA are not read.

### IPv6

Use the addresses in the same places, in brackets when a port follows: `--own [fd00::30]:5004`, `--to [fd00::40]:5004`. For a group, and for addresses that begin with `fe80`, the program must know which network is meant. Write its number after the address, such as `--own fd00::30%2`; on Linux its name works too: `%eth0`. `ip address` shows both. Both ends use IPv4, or both use IPv6.

The sockets for IPv6 have not been tried yet. The addresses, descriptions and announcements are tested.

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

## Several at once

Run the program once for each stream and give each a name:

```
fathom-netaudio receive --own 192.168.1.30:5004 --rate 48000 --as "Receiver one"
fathom-netaudio receive --own 192.168.1.30:5006 --rate 48000 --as "Receiver two"
fathom-netaudio streams
```

The apps and the station panel list the names, so nobody has to remember ports. `send` and `tcp-send` take a name too: `--stream "Receiver two"`. See [receive streams](receive-streams.md#names).

## Standards

RTP is written from RFC 3550 and its audio profile RFC 3551, 24-bit audio from RFC 3190, descriptions from RFC 8866, announcements from RFC 2974 and the groups from RFC 2365. For IPv6 the addresses are from RFC 4291, RFC 4193 and RFC 7346. Four things differ or are left out on purpose:

- Audio and announcements to a group are sent with a time to live of 1, so no router passes them on. RFC 2974 suggests 255 for announcements.
- There are no RTCP reports. A sender does not learn who listens.
- The end of a session is not announced.
- Treble that a sender raised first (`emphasis`) is not lowered again, so such audio sounds bright.
