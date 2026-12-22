# Pairing and the station gateway

**Status: reviewed on 2026-12-22. Not built yet, and no Fathom program listens beyond this computer.** The [answers](#answers-from-the-review) are at the end.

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

- It reaches the station only as an ordinary client on loopback, over the [station API](station-api.md). It is given no handle to the radio, the transmit lease or audio. The station, CAT, PTT, `rigctld` and modem ports stay on loopback and do not change.
- It accepts one address, on an interface this computer has now. It refuses `0.0.0.0`, `::` and public addresses. Private ranges are `10/8`, `172.16/12`, `192.168/16`, `100.64/10` (used by private network tools), `169.254/16`, `fc00::/7` and `fe80::/10`.
- It looks at the interface every second. When the address is gone it closes the listener and every connection, and says so. It never moves to another address. The operator turns it on again from the panel. The station itself carries on throughout.
- It opens no port on a router and contacts nothing on the internet.

The operator chose this over a separate program because there is one thing to run and set up. The cost is that TLS, passwords and untrusted input are handled in the process that owns the transmitter. These rules limit it:

- The gateway is its own crate, `fathom-gateway`, with `unsafe` forbidden. It does not depend on `fathom-rig`, `fathom-audio` or `fathom-stationd`, so it cannot call them.
- It has its own threads with fixed limits on connections, sizes and times. No station thread waits for it.
- When the gateway cannot start, the station starts without it and says why.
- A panic anywhere in the station releases the transmitter, and that includes the gateway's threads. The radio is left unkeyed, never keyed. Someone who found such a fault could interrupt a transmission, so malformed input is part of the tests.
- Turning the gateway off closes its listener and connections without stopping the station.

## What a device can do

| Role | Who can have it | Allowed |
|---|---|---|
| View | Any paired device, or anyone with the shared password | The redacted station report, dial, mode, split and who is transmitting |
| Tune | A code-paired device the operator granted | View, and set the dial and mode |

The gateway passes on only these. There is no message for PTT, the transmit lease, split, raw CAT, audio, files or settings, so a fault in checking a role cannot key the radio. Sending CW from a web page stays with the CW app, with its own approval and arming.

A tuning request is checked again by the station, as from any other client. The gateway drops requests that are more than 2 seconds old and accepts at most 10 a second from a device. When a device has not been heard for 5 seconds it can only view, and nothing it sent earlier is used. It tunes again after its operator presses a button on it, or not at all if the grant was taken back.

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

TLS 1.3 only, through `rustls`. On first start the gateway makes its own key and certificate, valid for the address and the computer's local name. The key file can be read only by the user who runs it. The fingerprint is the SHA-256 of the certificate's public key, shown in groups of four on the station computer.

**The weak spot is a phone's browser.** It has no reason to trust a certificate made at home, so it warns the first time. A person who accepts without comparing the fingerprint could be accepting someone else on the same network, who could then read the page and use the device's key. Three ways to handle that were compared:

| Way | Good | Bad |
|---|---|---|
| **A. Accept once and compare.** The pairing window shows the fingerprint and where to find it on the phone | Works everywhere, nothing to install | Depends on the person really comparing |
| **B. Install the station's own certificate authority on the device**, limited to local names and private addresses | No warning later, and an impostor is refused | Several steps on a phone. Some systems ignore the limits, so its key must be guarded |
| **C. Leave it to a private network tool** that encrypts and names devices | No warning, works away from home | Needs that tool and usually an account. Of no use at a field event without internet |

Chosen: A, with C working for those who have it because the address range is allowed. B is left out. Another Fathom program on a second computer has none of this trouble. It takes the fingerprint from the code and refuses any other.

Plain HTTP with encryption in the page's script was considered and rejected: whoever can change the traffic can change the script.

## Web page safety

- The key is in a cookie marked `Secure`, `HttpOnly` and `SameSite=Strict`, never in an address or in the page's storage.
- Every change needs a `POST` with an `Origin` that matches. Requests with another `Host` are refused, as the panel does now.
- No script, font or image comes from another site. A content security policy enforces it.
- Requests are at most 8 KiB, connections at most 32, and a request must arrive within 5 seconds.
- Names that devices send are shown as text, at most 40 characters.

The operator's controls are on the loopback panel. Any program on this computer can read that page today, which is fine for a page that changes nothing. Before it can accept a device, it needs a key of its own: starting the station with a gateway prints a one-time address that opens the controls in the operator's browser.

## Kept on disk

One file, readable only by the user: devices (name, role, hash of the key, when added, when last seen), the password's hash and the TLS key. A second file lists joins, refusals, grants and removals with times, for the operator. It holds no codes, passwords or keys, and neither file is part of a diagnostics export.

## New dependencies

`rustls` with `ring`, `rcgen` for the certificate, `argon2`, and `qrcode`. Their licenses (MIT, Apache-2.0, ISC) are in the allowed list. `cargo deny check` decides.

## Tests before it can be merged

- A wildcard, public or missing address is refused, and taking the address away closes everything.
- A code is refused when used twice, after 10 minutes, after 5 wrong tries, and without the operator's approval.
- A removed device is cut off during a request. A password session cannot tune, also with an edited registry file.
- Every message type of the station API that is not on the list is refused, by name, so a new one is refused until someone adds it.
- With a fake transmitter, no request from the network ever produces a PTT command.
- Oversized, slow and malformed requests, another `Host` or `Origin`, and a downgrade to an older TLS version are refused.
- A restart keeps devices and drops the open code.

Real phones, a real network change and a person comparing fingerprints cannot be tested in CI. They need a checklist run by the operator.

## Left for later

Finding the station on the network by itself (opt-in, and without a callsign), receive audio, waterfall, and club log sync, which will use this registry with its own role. A log invitation gives no radio control.

## Answers from the review

The operator answered on 2026-12-22:

1. **Certificate:** accept once and compare the fingerprint. Private network tools may be used. No station certificate authority.
2. **Second approval:** yes. The operator accepts each device on the station computer after it sends the code.
3. **What viewers see:** always the dial frequency. The station's callsign only if the operator turns it on. Names of connected devices and other callsigns are left out.
4. **Where it runs:** an option of `fathom-stationd`, not a separate program. The recommendation was a separate program. [Shape](#shape) lists what limits the risk.
