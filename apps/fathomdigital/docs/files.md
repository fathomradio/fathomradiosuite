# Files over the modem

`fathomdigital files` sends and receives files through a running [FathomModem](https://github.com/fathomradio/fathommodem). The modem owns the radio and must be started first. Start it with `--save-sessions DIR` on both stations if you want to resume a transfer that breaks. That option uses a draft of its next on-air format, which has only been tested on a simulator.

```sh
fathomdigital files listen
fathomdigital files send log.adi --to K1ABC
fathomdigital files send photo.jpg --to K1ABC --resumable
fathomdigital files broadcast bulletin.txt
fathomdigital files list
fathomdigital files resume 3
fathomdigital files save 4 received.adi
fathomdigital files delete 4
```

- **`send`** calls one station, sends the file and waits for its answer. The answer says that the whole file is there and matches the SHA-256 it was offered with. Ctrl-C stops following it. The modem goes on until it is done.
- **`broadcast`** sends a file once to everyone. Nobody confirms it, so it ends as sent.
- **`listen`** receives. Run it before the other station calls. The modem answers callers for as long as it runs, which keys the radio, so stay at the controls. In the window, **Connect to FathomModem and receive files** does the same.
- **`save`** copies a received file to where you want it. It never replaces a file. Until then it stays in FathomDigital's own folder.
- **`delete`** removes a transfer, its received file and what the modem kept of it.

One command or window uses the folder at a time.

## What the states mean

| Shown | Meaning |
| --- | --- |
| whole and checked | The receiving station has the file and its SHA-256 matched |
| delivered, not checked as a whole | The modem confirmed every byte, but the other station gave no answer. It may not run FathomDigital |
| received, not checked | Data came from a program that does not use this format |
| damaged | The file that arrived is not the one offered |
| sent | A broadcast went out |
| stopped | The transfer broke or was stopped. "can go on" means the modem kept it |

When `fathom-stationd` runs, it hears how each new transfer begins and ends, with the file's name, its size and the other station's call, never the contents. FathomLogger can keep these beside the log. Without a station nothing is lost: they wait in memory, up to 100, until one starts or the program ends.

Nothing is sent again or resumed by itself. The automatic transmissions are those that answer a station that calls while you receive files. Files are not encrypted.

## Format

The format inside a modem session is described in [`envelope.rs`](../crates/fathomdigital-files/src/envelope.rs): an offer with name, size and SHA-256, the file, and a 37-byte answer. The largest file is 16 MB. A received name is reduced to its last part, without control characters, so it cannot point to another folder.
