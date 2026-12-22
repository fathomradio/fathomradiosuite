# KISS port

The KISS port (8302 by default, on 127.0.0.1) lets AX.25 and other packet programs send short frames through the modem. Several programs can connect at once.

## Frames

A frame is `C0`, a command byte, the payload and `C0`. Inside the payload `C0` is written `DB DC` and `DB` is written `DB DD`. The high four bits of the command byte are the KISS port and the low four the command.

| Command | From a program | To a program |
| --- | --- | --- |
| `0` data | The payload is sent on the air as it is. The KISS port in the high bits is ignored. | Each frame received, always on KISS port 0. |
| `1` to `6`: TX delay, persistence, slot time, TX tail, full duplex, set hardware | Accepted and ignored. The modem does its own timing. | Never sent. |
| `F` return, and every other value | Accepted and ignored. There is no other mode to return to. | Never sent. |

The checksum of an AX.25 frame is left out, as usual with KISS. The modem has its own and drops frames that do not decode.

## Limits

- A payload is at most 357 bytes. A longer one is dropped, and no error goes back, because KISS has none. `serve --verbose` logs it. Set the packet length of an AX.25 program (often called PACLEN) to 256 or less to leave room for the address and control fields.
- Each payload goes out as one datagram to every station, without acknowledgement. The modem sends the datagram twice in the same over, and a receiver reports it once. Any other retry is up to the program.
- The modem does not read what is inside. It does not check callsigns or digipeat. The modem adds its own callsign on the air, whatever address the frame carries.
- Only FathomModem stations hear these frames. This is not 300 baud or 1200 baud packet, and cannot reach stations that use it.
- Overs take seconds, not the fraction of a second usual on VHF. Connected AX.25 needs long retry timers and a window of one frame to work at all, so prefer unconnected (UI) frames. For reliable transfers use the modem's own sessions through the command and data ports or the native API.
- Programs on the KISS port also receive datagrams that native clients send on datagram port 0. Native clients that want to stay apart use another `port`.
- The modem holds a frame while it hears another signal, so a frame may go out later than it was given.
