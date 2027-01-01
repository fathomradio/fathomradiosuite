# Pairing and the station gateway

**Status: reviewed on 2026-12-22 and built as `fathom-stationd --gateway`, off by default.** How to use it is in the [station API](station-api.md#devices-on-your-network). The [answers](#answers-from-the-review) from the review are at the end. Nobody has tried it with a real phone yet; the [checklist](#checklist-with-real-devices) lists what to look at.

## What it is for

A phone or a second computer near the station shows the station panel, and may tune the radio if the operator allows that device. The same registry later serves club log sync and the CW app's page.

Decided already, on 2026-12-22:

- A one-time code or QR lasts 10 minutes, shows a fingerprint to check, and adds one device that can be removed alone.
- A shared password is off until the operator sets one. Whoever joins with it can only view, always.
- Every device starts as view only. The operator grants tuning to one code-paired device at a time.

## Shape

The gateway is an option of `fathom-stationd`. It is off until the operator names an address:

```text
fathom-stationd --gateway 192.168.1.20:7320
```

- It reaches the station only as an ordinary client on loopback, over the [station API](station-api.md). It is given no handle to the radio, the transmit lease or the sound cards. The one thing it passes on directly is an order for the antenna, see [below](#the-antenna). The station, CAT, PTT, `rigctld` and modem ports stay on loopback and do not change.
- It accepts one address, on an interface this computer has now. It refuses `0.0.0.0`, `::` and public addresses. Private ranges are `10/8`, `172.16/12`, `192.168/16`, `100.64/10` (used by private network tools), `169.254/16` and `fc00::/7`, and this computer itself. `fe80::/10` is left out because a browser cannot open such an address.
- It looks at the interface every second. When the address is gone it closes the listener and every connection, and says so. It never moves to another address. The operator turns it on again from the controls. The station itself carries on throughout.
- It opens no port on a router and contacts nothing on the internet.

The operator chose this over a separate program because there is one thing to run and set up. The cost is that TLS, passwords and untrusted input are handled in the process that owns the transmitter. These rules limit it:

- The gateway is its own crate, `fathom-gateway`, with `unsafe` forbidden. It does not depend on `fathom-rig`, `fathom-audio` or `fathom-stationd`, so it cannot call them.
- The listener, certificate, codes and device registry are in `fathom-pairing`, which knows nothing of a station or a radio. The logger uses the same crate for club log sync, with its own address, port and registry, so a computer that joins a log gets no access to the station.
- It has its own threads with fixed limits on connections, sizes and times. No station thread waits for it.
- When the gateway cannot start, the station starts without it and says why.
- A panic anywhere in the station releases the transmitter, and that includes the gateway's threads. The radio is left unkeyed, never keyed. Someone who found such a fault could interrupt a transmission, so malformed input is part of the tests.
- Turning the gateway off closes its listener and connections without stopping the station.

## What a device can do

| Role | Who can have it | Allowed |
|---|---|---|
| View | Any paired device, or anyone with the shared password | The redacted station report, dial, mode, split and who is transmitting |
| Stop | Any code-paired device the operator accepted | Stop the transmitter, a turning antenna and tracking. Only the station computer allows transmitting again |
| Tune | A code-paired device the operator granted | View, and set the dial, the mode and the receive filter |
| Send | A code-paired device the operator allowed, one at a time, armed on its page | View, and ask the station's own apps to send one text. See [Sending](#sending) |
| Antenna | A code-paired device the operator allowed | View, and turn the rotator once to a bearing, stop it, and choose a named socket |
| Listen | A code-paired device the operator allowed, up to 4 at once, and only with `--gateway-receive` | View, and get receive audio and a waterfall |

The gateway passes on only these. There is no message for PTT, the transmit lease, split, raw CAT, sending audio, files or settings. A fault in checking a role could make an app that is armed at the station send a text, and nothing else.

**Stop** was added on 2026-12-26. It needs no turning on and no fresh stamp, because it can only end things, and it goes before any order that waits. It is not kept while the station does not answer: losing the station ends a transmission too. A session with the shared password does not have it, so a guest cannot end a contest.

A tuning request is checked again by the station, as from any other client. Every status carries a time from the station, and a request repeats the newest one. The gateway drops a request more than 2 seconds behind it, one made while the radio transmits, and one the station could not take in 2 seconds. It accepts at most 10 a second from a device. When a device has not been heard for 5 seconds it can only view, and nothing it sent earlier is used. It tunes again after its operator presses a button on it, or not at all if the grant was taken back.

## Sending

The maintainer decided on 2026-12-25 that a device the operator authorized may send all modes. This is the design for texts and recorded messages, of 2026-12-26.

**The gateway does not transmit. It asks.** It sends the station API's [message request](station-api.md#message-requests), as FathomLogger does for its function keys. An app of the station computer then sends the text: FathomCW, FathomDigital or `fathom-voice`. FathomCW and FathomDigital have to be armed there by the operator, and `fathom-voice` is ready while the operator runs it. The app checks the band and the mode, takes the transmit lease, and stands under the key guard, the watchdog and the interlocks. The gateway still cannot ask for the lease. The other way, a sender inside the gateway, would have put audio and keying into the process that takes untrusted input.

| Limit | How |
|---|---|
| A device paired by a code | A session with the shared password never sends |
| A permission that starts off | **May transmit**, for the device and for its operator |
| Arming each time | A button on the device's page. Not kept, and ended by 3 seconds of silence or 10 minutes without a text |
| One owner of the transmitter | One armed device, one text at a time, and the station's lease above it |
| The watchdog | The station's own, for every app |
| A stop when the connection is lost | The gateway sends `message_stop` for the text after 3 seconds without the device, and when the gateway itself ends. A lost station stops the app by itself |
| Nothing resumes | A text has a new number each time and is asked for once. One that no app takes in 4 seconds is called back |
| Nothing sends unattended | There is no repeat, no timer and no queue. Each text is one press |

A text is refused when it is more than 2 seconds behind the station's stamp, while the radio transmits, and after **Stop the station**. The history names the device and its operator, and not the text.

### The log

Added on 2026-12-26, so that one page and one pairing are enough to operate from a phone, a tablet or a desktop browser: the radio, sending and the log. The screens of FathomLogger stay for a TV and for a second person who only writes.

The gateway keeps no log and reads no file. It asks FathomLogger over the station API ([`log_request`](station-api.md#the-log)), and the station gives the answer to nobody else. Two people have to allow it: the operator of the station with **May use the log**, for the device and its operator, and the operator of FathomLogger, who chooses there whether the log is shown and whether contacts can be added. A guest with the shared password never sees it. Contacts can be added and not corrected or deleted. The logger checks each one as if it had been typed in its window.

### A live voice

Added on 2026-12-26. An operator talks through the microphone of the device while they hold a button. The limits above hold as for a text. Three questions are new.

- **Who holds the key.** `fathom-voice`, not the gateway, and only when its owner started it with `--live`. The gateway hands it pieces of sound over the station API ([`voice_sound`](station-api.md#a-live-voice)). The first piece is the press. The program takes the lease and keys, or refuses, as for a recorded message.
- **A connection that goes away.** Pieces come about ten times a second. When none came for 0.7 seconds, `fathom-voice` unkeys by itself. It needs no word from the device, the gateway or the station for that. The end of the gateway or of the station has the same effect. An over lasts at most 90 seconds.
- **Words that arrive late.** Each piece says when it was spoken, on the station's clock as the page knows it from the last answers. One that is more than 0.9 seconds old is refused, and ends the over. So does a missing piece, and more than 0.65 seconds of sound that the device could not hand over yet. Nobody hears a word in the middle of the other station's answer.

What ended is never taken up again, also not when the button is still held as the connection comes back. The operator presses again. The sound is 8 kHz in one channel, which holds the 3 kHz of a phone signal. 0.3 seconds are held back at the start, so that a slow moment on the network is not heard. The microphone is open only between two presses of its own button, and closes when the page is left or hidden. No sound is kept.

## The antenna

Added on 2026-12-26. Over the station API any program of this computer can ask to turn the antenna, and it turns only after a press on the station panel. A person who is away cannot press there. Their order was already pressed, on a device the operator allowed, so it must not look like any program's request.

The station therefore hands the gateway one small queue. It takes three orders: turn to a bearing, stop, and choose a socket by its name. Nothing for the dial, the transmitter or a file fits into it, and no program can reach it over the station API. An order is dropped after 2 seconds. The station checks it as it checks its own panel: the rotator's limits, no turn while an app has the rotator or another turn runs, and no other socket while the radio transmits.

There is nothing to turn on before, since each press is one order of its own. A turn ends by itself, so it goes on when the device goes away.

## Operators

Added on 2026-12-26. An operator is a name with permissions of its own. A device that is given to one can do only what is ticked for both. That lets several people share a device's rights without a new pairing, and takes back everything a person may do with one tick. It is not a login: whoever holds the device is taken for the operator it was given to. A device whose operator was removed can only view.

## Receive audio and waterfall

`--gateway-receive 127.0.0.1:7312` names a [receive stream](receive-streams.md) on this computer. Without it there is nothing to listen to, and the controls do not offer it.

- **May listen** is a permission of its own, off for every new device. A password session never has it.
- The gateway is an ordinary client of that stream, which only receives. It connects when a device asks, and leaves 5 seconds after the last one stops.
- Audio is 8 kHz mono in 16 bits, up to 3.4 kHz. The waterfall is 1,024 levels across the I/Q of the source, 6 lines a second. A source without I/Q gives a waterfall of its audio, 0 to 4 kHz.
- A device asks for what comes after the number it has, `GET /audio/N` or `GET /lines/N`, and `new` to begin. It can say nothing else. The last 4 seconds of audio and 64 lines are kept in memory, and never on disk.
- Taking the permission back works at the next request, a fraction of a second later.

## Joining with a code

1. On the station computer the operator chooses **Add a device**. The gateway makes a code of 8 characters from an alphabet of 32 without look-alikes (40 bits), and a QR with the address, the code and the certificate's fingerprint.
2. The new device opens the page and sends the code and a name for itself.
3. The station computer shows the name and address, and the operator accepts or refuses it. A code alone is not enough.
4. The device gets a random 256-bit key. The gateway stores only its SHA-256.

A code works once. It ends after 10 minutes, after 5 wrong tries from anyone, or when the operator closes the window. Only one code exists at a time.

Removing a device deletes its entry and closes its connections within a second. Granting, accepting and removing are possible only on the station computer.

## Joining with the shared password

- At least 12 characters, stored with Argon2id.
- A session lasts 12 hours and is marked as a password session. The role check refuses to raise it, whatever the registry says.
- Changing or removing the password ends every session that used it.
- After 5 wrong tries an address waits 1 minute, and longer each time. All addresses together get 60 tries an hour.

## Encryption

TLS 1.3 only, through `rustls`. On first start the gateway makes its own key and certificate for its address. The key file can be read only by the user who runs it. The fingerprint is the SHA-256 of the whole certificate, because that is what a phone's browser shows, in groups of four on the station computer.

The certificate lasts 820 days, since some phones refuse a longer one outright. In its last 30 days a start of the station makes a new one with a new fingerprint, and each device must accept that once. A new address keeps the certificate. The key exchange is not one that resists a future quantum computer: the library that offers it has a license this project does not accept.

**The weak spot is a phone's browser.** It has no reason to trust a certificate made at home, so it warns the first time. A person who accepts without comparing the fingerprint could be accepting someone else on the same network, who could then read the page and use the device's key. Three ways to handle that were compared:

| Way | Good | Bad |
|---|---|---|
| **A. Accept once and compare.** The pairing window shows the fingerprint and where to find it on the phone | Works everywhere, nothing to install | Depends on the person really comparing |
| **B. Install the station's own certificate authority on the device**, limited to local names and private addresses | No warning later, and an impostor is refused | Several steps on a phone. Some systems ignore the limits, so its key must be guarded |
| **C. Leave it to a private network tool** that encrypts and names devices | No warning, works away from home | Needs that tool and usually an account. Of no use at a field event without internet |

Chosen: A, with C working for those who have it because the address range is allowed. B is left out. Another Fathom program on a second computer has none of this trouble. It keeps the fingerprint the operator compared and refuses any other certificate before it sends anything.

Plain HTTP with encryption in the page's script was considered and rejected: whoever can change the traffic can change the script.

## Web page safety

- The key is in a cookie marked `Secure`, `HttpOnly` and `SameSite=Strict`, never in an address or in the page's storage.
- Every change needs a `POST` with an `Origin` that matches. Requests with another `Host` are refused, as the panel does now.
- No script, font or image comes from another site. A content security policy enforces it.
- Requests are at most 8 KiB, connections at most 32, and a request must arrive within 5 seconds.
- Names that devices send are shown as text, at most 40 characters.

The operator's controls are a page of their own on loopback, apart from the panel, which still changes nothing. Any program on this computer can reach that port, so the page needs a key. A link that works once opens it in the operator's browser. A new link replaces a used one, in a file only that user can read, and `fathom-stationd gateway-link` prints it.

## Kept on disk

One file, readable only by the user: devices (name, role, hash of the key, when added, when last seen), the password's hash and the TLS key. A second file lists joins, refusals, grants and removals with times, for the operator. It holds no codes, passwords or keys, and neither file is part of a diagnostics export.

## New dependencies

`rustls` with `ring`, `rcgen` and `time` for the certificate, `argon2`, and `qrcode`. Their licenses (MIT, Apache-2.0, ISC) are in the allowed list. `cargo deny check` decides.

## Tests

All of these run with `cargo test`. The transmitter is a fake that is allowed to key.

- A wildcard, public or missing address is refused, and taking the address away closes everything.
- A code is refused when used twice, after 10 minutes, after 5 wrong tries, and without the operator's approval.
- A removed device is cut off during a request. A password session cannot tune, and it is never looked up in the registry file.
- The network side has fifteen requests: join, password, turn on tuning, tune, antenna, turn on sending, send, talk, log, stop sending, stop, leave, status, audio and lines. Every other path is refused, also when it has the name of a station message.
- With a fake transmitter, no request from the network ever produces a PTT command. A text or a voice only reaches an app that sends, and a stop follows it when the device falls silent.
- A voice ends when its pieces stop, when one is missing or late, and after 90 seconds, and it does not go on afterwards.
- Oversized, slow and malformed requests, another `Host` or `Origin`, and a downgrade to an older TLS version are refused.
- A restart keeps devices and drops the open code.

## Checklist with real devices

CI cannot do these. Run them with the radio's transmitter off or on a dummy load:

1. Open the address on an iPhone and on an Android phone. Find the certificate's SHA-256 in the browser and compare it.
2. Scan the QR with each phone's camera. The page should open with the code filled in.
3. Accept the phone, let it tune, and tune a receiver.
4. Lock the phone for ten seconds. It should have to turn tuning on again.
5. Leave the Wi-Fi with the station computer. The controls should say that the address went away, and stay off after it returns.
6. On a dummy load, allow and arm sending, hold **Hold to talk** and listen to the signal on another receiver. Then leave the Wi-Fi while you hold it. The radio should receive again within a second.
7. Remove the phone while it shows the dial. It should be out within a second or two.

## Finding the station

`--gateway-announce` lets a computer on the same network find the gateway, so nobody types an address. It is off by default. The gateway then answers Multicast DNS questions (RFC 6762 and RFC 6763) for `_fathom-station._tcp.local`, on the network of its own address only and only while it is open there.

- An answer has the address and the port. There is no callsign, computer name or version in it.
- `fathom-stationd nearby ADDRESS` asks on the network of this computer's `ADDRESS` and lists who answers. It asks nothing until it is run.
- A program can only answer for the address its packet comes from, and only with a private one.
- Anyone on the network could answer, so a found address is only a suggestion. Joining still needs the fingerprint to match, a code and the operator's yes.
- It gives at most ten answers a second. It uses IPv4, and many guest and routed networks do not carry it. Typing the address or scanning the QR always works.

`fathom_pairing::nearby` does both sides, so a club log can use it too.

## Left for later

Club log sync, which will use this registry with its own role. A log invitation gives no radio control.

## Answers from the review

The operator answered on 2026-12-22:

1. **Certificate:** accept once and compare the fingerprint. Private network tools may be used. No station certificate authority.
2. **Second approval:** yes. The operator accepts each device on the station computer after it sends the code.
3. **What viewers see:** always the dial frequency. The station's callsign only if the operator turns it on. Names of connected devices and other callsigns are left out.
4. **Where it runs:** an option of `fathom-stationd`, not a separate program. The recommendation was a separate program. [Shape](#shape) lists what limits the risk.
