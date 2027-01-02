# Shared UI specification

FathomLogger, FathomCW, FathomDigital, and FathomModem are one product family. A person who learned one window should already know the others: the same type, the same chrome, the same themes, the same focus ring, and the same way settings open. The shared kit lives in [fathomradio/fathom](https://github.com/fathomradio/fathom). The apps are [fathomradio/fathomcw](https://github.com/fathomradio/fathomcw), [fathomradio/fathomdigital](https://github.com/fathomradio/fathomdigital), [fathomradio/fathommodem](https://github.com/fathomradio/fathommodem), and [fathomradio/fathomlogger](https://github.com/fathomradio/fathomlogger).

Words, window layout, settings, shortcuts, color meanings and command-line rules for the whole family are in the [interface guide](https://github.com/fathomradio/fathom/blob/main/docs/interface.md). `@fathom/ui` draws the shared parts: the top bar, Settings, Help and the panels. This page holds what is particular to FathomLogger. Where the two differ, the interface guide wins.

## Stack

| Piece | Choice |
| --- | --- |
| Window | Tauri v2 |
| UI | React 19, TypeScript |
| Build | Vite 8 |
| Style | Tailwind CSS v4 |
| Primitives | Radix UI |
| Icons | Lucide |
| Lint | oxlint |
| Type | IBM Plex Sans and IBM Plex Mono, shipped with `@fontsource` (weights 400 and 500, Sans also 600) |

The window does not load fonts from the network. The packages are bundled, the same way FathomCW bundles them.

## Window

| Property | Value |
| --- | --- |
| Title | Fathom Logger |
| Identifier | `radio.fathom.logger` |
| Default size | 1280 × 820 |
| Resizable | yes |
| Chrome | the platform window, not a custom title bar |
| Dev server | `http://127.0.0.1:43120`, bound to loopback |

The shell restores size and position on the next launch. The page is not served on a LAN port. A helper socket, including the suite bus, binds to `127.0.0.1` only. The logger's club log sharing over a network is the exception, off until the operator turns it on.

FathomCW's identifier is `radio.fathom.app` and its dev server is `127.0.0.1:43117`. FathomDigital is `127.0.0.1:43118`. FathomModem is `127.0.0.1:43119`. FathomLogger is `127.0.0.1:43120`. The four ports stay distinct so the apps can run together.

## Typography

```css
--font-sans: "IBM Plex Sans", ui-sans-serif, system-ui, sans-serif;
--font-mono: "IBM Plex Mono", ui-monospace, monospace;
```

Sans is for labels, buttons, and prose. Mono is for callsigns, frequencies, RST, exchanges, park references, and anything the operator compares character by character. Frequencies are tabular: the same digit widths in a column.

Buttons, inputs, and selects inherit the page font. Do not set a different face on a control.

## Color tokens

These are the FathomCW tokens. Names and values stay aligned. A change to a value is a suite change: edit this spec and the other apps together.

| Token | Deep (built-in dark) | Night | Daylight |
| --- | --- | --- | --- |
| `--color-abyss` | `#07090c` | `#070101` | `#eef2f5` |
| `--color-panel` | `#10161c` | `#120404` | `#ffffff` |
| `--color-line` | `#243140` | `#3b1010` | `#b9c6d1` |
| `--color-ink` | `#e7eef2` | `#ff8f7a` | `#0b1620` |
| `--color-muted` | `#8aa0ae` | `#a8584c` | `#475b6a` |
| `--color-amber` | `#f0a202` | `#ff4d2e` | `#a65f00` |
| `--color-foam` | `#7dffe1` | `#ff7a5c` | `#005f4e` |

Roles:

- **abyss** is the page background.
- **panel** is a drawer, a card, or the entry bar.
- **line** is a hairline, a divider, or an input border.
- **ink** is primary text.
- **muted** is secondary text.
- **amber** is the accent: focus, the primary action, a needed entity.
- **foam** is a confirmation or a new multiplier.

Tailwind v4 exposes them with `@theme`, as FathomCW does, so utilities are `bg-abyss`, `text-ink`, `border-line`, `text-amber`, `text-foam`.

## Themes

The attribute is `data-theme` on `:root`.

| Theme | `data-theme` | Behavior |
| --- | --- | --- |
| System | `system` | Follows the OS light or dark setting and the OS accent. This is the default. |
| Deep | `deep` | The built-in dark tokens in the table (`data-theme="deep"`). FathomCW leaves these as the `@theme` defaults. |
| Night | `night` | Red, dim, for a dark shack. |
| Daylight | `daylight` | High contrast for a bright room. |

System, copied from FathomCW:

- `color-scheme: light dark`.
- Page colors come from `Canvas` and `CanvasText`, mixed the same way as FathomCW's stylesheet.
- `--color-amber` follows `AccentColor`, shaded toward black in light mode and toward white in dark mode so it stays readable.
- `--color-foam` in light mode is `#005f4e`.

Night exists so a shack at night is not a bright white page. It is not a second design. Same layout, different tokens.

The active theme is a setting, remembered, and included in a settings backup. A backup does not include API tokens or the on/off switch for any upload.

## Focus, density, and chrome

- `:focus-visible` is a 2px solid `var(--color-amber)` outline, offset 1px. Do not remove outlines. Do not replace them with a glow that only shows on hover.
- Hit targets in the entry line are at least 32px tall. The log table can be denser: one QSO per row, mono call and frequency.
- The top bar carries, from left to right: the mark and name, the clock, frequency, mode, band, **Hold frequency**, **Start phone contact**, **Satellite**, the apps that are connected, my callsign and the operator, then the app's windows, **Tools**, **Layout…**, **Help** and **Settings**. An app is listed only while it is connected, and a decoder that reports over UDP by its own name. With none connected there is no list. The app that controls the radio has the amber ring.
- Settings open in one panel along the right edge, with tabs. The shortcut is `S`.
- `?` opens **Help** at the keyboard shortcuts. `Esc` closes the window on top. `Esc` does not delete the QSO being typed unless the entry line itself is focused and the operator confirms a clear.

## Keyboard-first logging

The logger is used with the hands on the keyboard during a run. The mouse still works. It is not required to log a contact.

The call field is focused when the window opens and after every successful log.

| Key | Action |
| --- | --- |
| Type | The call field, unless another field is focused |
| `Tab` / `Shift+Tab` | Call, sent report, received report, sent exchange, received exchange, comment |
| `Enter` | Log the QSO if it validates. Return focus to the call field and select its contents |
| `Enter` in contest mode | Send the next message of the contact; at its end, log and send. `Shift+Enter` logs only |
| `Alt+R` | In contest mode, change between Run and Search |
| `Ctrl+K` | Type a text and send it with Enter, in CW, RTTY and PSK |
| `Page Up` / `Page Down` | In the entry line, CW messages 2 wpm faster or slower |
| `Alt+X` | With an entry line for a second radio, change to the other line |
| `Esc` | Close the window on top, or clear the uncommitted entry when the entry line is focused |
| `S` | Settings |
| `?` | Help, at the keyboard shortcuts |
| `Ctrl+F` | Log search |
| `Alt+Up` / `Alt+Down` | Previous and next spot |
| `Ctrl+Enter` | QSY to the selected spot. This sends a bus request. It does not open a COM port |
| `F1`–`F8` | Ask the station to send that key's message: CW text for CW, a recording for phone. This sends a bus request. The logger never keys the radio |
| `Esc` after a message | Stop the message. A second `Esc` clears the entry line as usual |

A dupe (same call, band, and mode in the open contest, or the same call inside the operator's dupe window for a general log) is drawn in muted ink with a strike, before Enter. Enter on a dupe does not log it unless the operator confirms. A new multiplier is foam. A needed award entity on a spot is amber.

The log table is a grid, not a card list. Arrow keys move the selected row when the table is focused. Enter on a row opens it. The entry line keeps focus during a run; the table does not steal it.

## Entry line

One row. No modal for an ordinary QSO.

Left to right: call, sent report, received report, exchange sent, exchange received, comment, then the derived readouts (band, frequency, mode, grid, park or summit, dupe, multiplier). Readouts are not tab stops. Frequency and mode come from the rig hub when a suite app owns the radio, and from the entry line when it does not.

POTA and SOTA references are typed into the comment-side fields for "my reference" and "their reference", or filled from the spot. A two-fer is two references separated by a comma (`US-9998,US-9999`). The catalog resolves a known reference to a name under the field. An unknown reference still logs; the name stays blank.

## Spots and QSY

The spot list is a second pane, same row height and mono calls as the log. Columns: call, frequency, mode, source marks, comment. Needed entities use amber text. Worked entities stay ink. Dupes are muted.

**Activity** lists contacts, heard stations and file transfers together, newest first, for a call or any log search. Each row says **Contact**, **Heard** or **Transfer**, and the last two name who reported it. Keeping them is off until the operator turns it on. Deleting them takes a second press and never touches a contact.

**Band map** swaps the list for one band drawn to scale, low at the top. It opens on the radio's band and follows the radio to another band. Labels that would touch spread out around their frequencies, each with a line to its place on the scale. The radio's frequency is an amber mark, hidden when the reading is stale. A worked spot also says "worked", so the state does not depend on color or the strike. A click selects, a double click or `Ctrl+Enter` QSYs, and `Alt+Up` / `Alt+Down` move in frequency order. Clicking the scale does nothing. The choice between list and band map is remembered.

**Map** uses the same selection for the map and keyboard station list. The log and spot filters still apply. Selecting a grid leaves the radio and log alone. Use **Open contact** for a saved record or **Draft** for a spot. A spot without a grid of its own is placed by the grid the same station gave when it was last worked, and says "grid from your log". Contacts with a station at a park or summit or signing with a `/` do not count, and a spot of a station at a park or summit is not placed this way.

Select a report and choose **Draft** to fill an empty entry without tuning. The source and UTC stay visible while reviewing. A contact picked in FathomCW or another suite app opens the same way, or waits under the entry line with **Open** and **Dismiss** while another entry is in progress. **Hold frequency** also freezes automatic updates for manual entry. Frequency and mode stay editable. **Release frequency**, saving or clearing resumes following a fresh reading. Tuning is unavailable during the hold.

`Ctrl+Enter` on a row publishes `SuiteEvent::Qsy` for the radio owner. If no peer owns the radio, it tunes another logger's radio the operator allowed, or fills the call in at a decoder on that band and mode. A line under the controls names the destination, or why there is none. Otherwise the frequency is copied into the entry line and nothing is transmitted. FathomLogger does not key the radio.

## Settings

| Tab | Contents |
| --- | --- |
| Station | My callsign, operator, my grid square, power, antenna, radio, where you operate from, first steps |
| Radio | What Fathom Station reports, which radio to follow, antennas, voice recording. No serial settings |
| Spots | One switch per source, all off by default, and DX clusters |
| Online services | Online logs with one switch each, all off by default, queue and last error; callsign lookup; lists for offline use |
| Entry and messages | Entry fields, the F1 to F8 messages, call files |
| Log files | Import, export, backup and other programs, recently deleted |
| Display | Theme, units, zoom, layout, other screens |
| System | Updates, offline use |

## Suite-wide rule

When a better pattern shows up in one app, all of them adopt it. Change it in `@fathom/ui` and the interface guide first, then move the apps to that version. A pattern is not done while the apps disagree.

Do not fork the tokens locally "just for the logger". A logger-only color is a bug.

## What this spec does not include yet

The Tauri project is in `src-tauri/` and the React tree in `web/` ([roadmap.md](roadmap.md) Phase 2).
