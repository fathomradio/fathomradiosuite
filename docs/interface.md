# Interface guide

A person who knows one Fathom app knows the others. The same thing has the same name, place, color, shortcut and behavior in every window, on the station pages and on the command line. `@fathom/ui` draws the shared parts. When a better pattern shows up in one app, change it here and in all of them.

## Words

- Write for two readers at once. Use the standard radio term as the label (RIT, SWR, AOS), because operators look for it. Explain it in the hint, the tooltip or **Help > Radio terms**, because newcomers need that.
- Use American spelling, sentence case, and present tense. Address the operator as "you".
- A button starts with a verb and names what it acts on: **Save rule**, **Turn antenna**, **Remove from list**. An ellipsis means that a window or a choice follows.
- Say what happened, then what to do: "Enter the frequency in MHz, such as 14.025."
- Do not use a color, an arrow or an icon as the only sign of something.
- `@fathom/ui/wording` finds ruled-out wording. Each app runs it as a test.

| Use | For | Not |
| --- | --- | --- |
| My callsign, My grid square | The operator's own | Your call, Station call, Home locator |
| Call, Grid | The other station's | Their call |
| Frequency | What the radio is tuned to | Dial, place |
| Audio frequency | Where a signal lies in the receiver's sound, in Hz | Place, center |
| Decode | Turn a signal into text or a picture | Read |
| Start listening, Stop listening | Taking in receiver audio | Listen, Start, Go |
| Allow transmitting, Stop transmitting | The permission | Arm, let apps send |
| Transmit, Transmitting | The radio is on the air | Key, sending on the air |
| Tune | Set the radio to a frequency | Go to, QSY |
| Tune carrier | Send a steady carrier for adjusting | Tune, tone |
| Log contact | Save a contact | Log it, Save |
| Spot | A report of a station on the air | Heard station |
| Default | What applies until you choose | Usual, normal |
| Save, Open, Export, Import | Files. Always with an ellipsis | Keep, Load |
| Remove | Take out of a list. The thing itself stays | Forget, take off |
| Delete | Destroy a record or file | Remove |
| Clear | Empty a field or a view | Wipe, forget |
| Memories | Saved frequencies. `M` saves the one you are on | Kept frequencies, bookmarks |
| Play audio | Hear a station or a recording on this computer | Listen |
| Theme, Units, Zoom | Settings under Display | Look, Distances, Size |
| Not responding | Nothing answers at the address | Not there, gone |

## Window

`AppBar` draws the top bar. From left to right: the mark and name, the clock, frequency and mode, the app's own controls, the app's own windows, **Help** and **Settings**. Help and Settings stay in the top right corner however the rest wraps.

- The clock shows `03:14:07 UTC`. Local time ends in `local`. Contacts are logged in UTC either way.
- What a person watches comes first: the waterfall, the log, the list of passes. Lists that follow from it stand beside it, or below it where the window is narrow.
- **Settings** is one panel along the right edge (`SidePanel`). Its tabs come in this order, and an app leaves out what it does not have: **Station**, **Radio**, **Audio**, the app's own tabs, **Display**, **Backup**, **System**. System holds updates, offline use and diagnostics. **Display** starts with `DisplaySettings`: theme, units and zoom.
- **Help** is one window in the middle (`HelpWindow`): **Getting started**, **Manual**, **Keyboard shortcuts**, **Radio terms**, **About and support**.
- Other windows of an app use `SidePanel` too. Every one closes with **Close**, `Esc` or a click outside.
- An empty view says what will appear there and what to press first.

## Shortcuts

Letter keys work while no field has the focus.

| Key | In every app |
| --- | --- |
| `?` | Help, at the keyboard shortcuts |
| `S` | Settings |
| `Esc` | Stop a transmission, close the window on top, or drop the selection, in this order |
| `Ctrl` with `+`, `−`, `0` | Zoom |
| `Ctrl+Shift+S` | Screenshot |

| Key | Where an app has it |
| --- | --- |
| `Enter` | Do the main action for the selected item |
| `Ctrl+Enter` | Transmit the message, or tune to the selected spot |
| `Up`, `Down`, `Page Up`, `Page Down`, `Home`, `End` | Move in a list |
| `+`, `−`, `0` | Zoom the map or waterfall that has the focus |
| `F1` to `F8` | Send the message on that key |
| `R` | Start or stop recording |

## Colors

Each meaning has one color token. The words beside it say the same.

| Token | Meaning |
| --- | --- |
| `amber` | The main action, the selection, the focus, a warning, and transmitting |
| `foam` | Working, connected, receiving, confirmed |
| `muted` | Secondary text, worked before, off |
| `tone-new` | New: a country, band or mode not worked yet |
| `tone-mult` | A contest multiplier |
| `tone-star` | On your watch list |
| `tone-cue` | Calling now, or changed just now |
| `tone-alarm` | A failure, or a limit passed |

`tones.css` in `@fathom/theme` holds the tones, mixed with the ink of the theme so they can be read on light and dark pages.

## Command line

- `--help` and `-h` print, in this order: name and version, one line on what the program does, **Usage**, **Commands**, **Options** under headings, **Examples**. Lines are at most 80 characters.
- `--version` and `-V` print the name and the version.
- A program with several commands takes `help COMMAND` and `COMMAND --help`.
- An error is one line on standard error: the program's name, what is wrong, and how to go on. An error ends with a status other than 0.
- Results go to standard output, everything else to standard error.
- An option has the same name everywhere: `--station`, `--listen`, `--name`, `--output`. A default is written as `Default 127.0.0.1:7311`.
