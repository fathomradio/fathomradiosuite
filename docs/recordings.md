# Shared list of recordings

Each app keeps its recordings where it always did. `fathom-recordings` adds one list of them, so an operator can find a recording without knowing which app made it.

The list is a folder of the user: `fathom/recordings` in `~/.local/share` (or `XDG_DATA_HOME`) on Linux, in `~/Library/Application Support` on macOS and in `%LOCALAPPDATA%` on Windows. It holds one small JSON file for each recording and no sound.

| Field | Meaning |
| --- | --- |
| `file` | Where the recording is, as an absolute path |
| `kind` | `audio`, `iq` for samples that a receiver program can tune in, or `contact` for both sides of a contact |
| `from` | The app that made it |
| `start_ms` | UTC milliseconds since 1970 of the first sample. Zero is not known |
| `seconds` | Its length |
| `freq_hz` | The dial, or the middle of I/Q |
| `mode`, `call`, `note` | The mode, the station that is heard, and anything else, such as the satellite |

## For an app

- Call `add` when a recording is complete. Do not add one that is still written, one the operator threw away, or a file that the app only plays.
- Adding the same file again replaces what is known of it.
- An app that could not add a recording has still made it. Write the problem to the log and go on.
- `list` gives the newest first. An entry whose file was deleted leaves the list by itself. One on a drive that is not plugged in stays, with `bytes` as null.
- `forget` takes an entry off the list and never touches the recording.
- `RecordingList` in `@fathom/ui` shows the list, finds in it, and has one button that the app chooses, such as **Play**.

Nothing leaves the computer. The list is not on the station bus or in the diagnostics report. The station panel shows it under **Recordings** and plays nothing.
