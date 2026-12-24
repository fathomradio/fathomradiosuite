# Receive streams

`fathom-stream` carries received I/Q or audio from one program to others on the same computer. FathomSDR is the first source. A source listens on a loopback TCP port, `127.0.0.1:7312` unless told another, and only after the operator starts it. Neither side opens an address that is not loopback.

Streams are receive-only. A client says once what it wants to receive. No message tunes, keys or controls anything, and a source disconnects a client that sends more than its request. Tuning stays with the [station API](station-api.md).

## Opening a stream

The client connects and sends one line of JSON, ended by a newline and at most 4096 bytes long, within 2 seconds:

```json
{"client":"fathomcw","versions":[1,1],"payload":"iq","sample_rate":192000,"queue_blocks":64}
```

| Field | Meaning |
| --- | --- |
| `client` | A name to show the operator |
| `versions` | Oldest and newest stream version the client reads |
| `payload` | `iq` or `audio`. A source offers at most one stream of each |
| `sample_rate` | A rate the client requires. Leave it out to take the source's rate |
| `queue_blocks` | Blocks to hold for this client, 1 to 256 |

The source answers with one line. It agrees on the highest version both have, or says why not and closes:

```json
{"agreed":{"client":"fathomcw","version":1,"payload":"iq","sample_rate":192000,"queue_blocks":64}}
{"refused":"audio is not offered"}
```

A source serves 16 clients at most.

## Names

A source can have a name, so that several run at the same time and programs find them. The source then writes one small file into `fathom/streams` in the user's data folder: the name, the program, the loopback address, and the sample rate of `iq` and `audio`. It holds a lock beside it as long as it runs. The system lets go of the lock however the program ends, so a crashed source is not listed.

- `named_streams` lists what runs, at most 32, without connecting to anything. `find_stream` finds one by name. Capital letters do not matter.
- A name has 1 to 32 letters, digits, spaces, `-`, `_` and `.`, and can be used by one stream at a time.
- A file that names an address outside this computer is not used.
- Nothing starts or stops a stream through this list.

## Version 1 frames

Frames follow the answer, from the source only. All numbers are little-endian. A frame is a `u32` length, a kind byte, and the body. The length counts the kind byte and the body, and is at most 524,330.

**Kind 1, block.** A run of samples from one tuning.

| Offset | Type | Field |
| --- | --- | --- |
| 0 | `u64` | Tuning epoch. It rises with every retune or restart of the source |
| 8 | `u64` | Index of the first sample since the source started |
| 16 | `f64` | Centre of I/Q, or the receiver's dial for audio, in Hz. NaN when unknown |
| 24 | `i64` | UTC of the first sample in ns since 1970. The lowest value when unknown |
| 32 | `f32` | Receiver gain in dB. NaN when unknown |
| 36 | `u32` | Samples at full scale |
| 40 | `u8` | Bit 0: the block does not continue the previous one. Ignore other bits |
| 41 | `f32` … | Samples, full scale ±1. I/Q is I then Q |

A block holds at most 131,072 values, which is 65,536 I/Q samples.

**Kind 2, gap.** The client fell behind and lost its oldest blocks: `u64` blocks, then `u64` samples. The next block starts that many samples later. Other clients lost nothing.

**Kind 3, end.** The source ended. The body is the reason in UTF-8. The connection closes after it. A connection that closes without this frame was cut off.

## Using it

```rust
let request = StreamRequest::new("example", Payload::Iq);
let mut stream = StreamClient::connect(fathom_stream::default_addr(), &request, timeout)?;
let mut follow = Continuity::new();
while let Some(event) = stream.next_event()? {
    if let Event::Block(block) = event {
        match follow.observe(&block) {
            Step::First | Step::Continues => {}
            Step::Retuned { .. } | Step::Missing { .. } | Step::Discontinuity => reset_filters(),
            Step::Stale => continue,
        }
        use_samples(&block);
    }
}
```

A source may be quiet for any length of time, so a client does not treat silence as a fault. After any error, open a new stream. Nothing is replayed.

A change to the meaning or layout of a frame needs a new version. A source keeps serving the versions its clients still use.
