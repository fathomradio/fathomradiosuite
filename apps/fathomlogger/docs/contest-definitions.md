# Contest definitions

A contest definition is a JSON file that tells FathomLogger how a contest scores. Load one from the Contest dialog with **Load definition…**. The window then scores, checks dupes and counts multipliers by the file, and a new contest needs no release.

Nine definitions come with the logbook and are chosen by name in the same dialog: ARRL Field Day (2026 rules), Winter Field Day (2027 rules, version 3), the CW, SSB and RTTY North American QSO Parties (2027 rules), CQ World Wide CW and SSB (2026 rules), and CQ WPX CW and SSB (2026 rules). They are in [`crates/fathomlogger-core/contests/`](../crates/fathomlogger-core/contests/). Choosing one fills in its next dates. Check them against the sponsor's current rules before the contest.

The files in [`contests/`](contests/) are fictional examples. Copy one and change it to match a sponsor's published rules.

| Key | Meaning | Default |
| --- | --- | --- |
| `id` | The ADIF `CONTEST_ID` the contacts carry, one word. | required |
| `name` | The contest's name, shown in the dialog. | none |
| `exchange` | What the contest exchanges, for the operator to read. | none |
| `pointsPerQso` | Points for a contact in a mode group that `points` leaves out. | `1` |
| `points` | Points by Cabrillo mode group: `CW`, `PH`, `FM`, `RY` or `DG`. | none |
| `multipliers` | A list of `{ "kind": …, "per": … }`. | none |
| `dupe` | `band-mode`, `band` or `contest`: where working a call again is a dupe. | `band-mode` |
| `rover` | When `true`, a rover may work a station again from each new location: its own county (`MY_CNTY`) or else its own grid square (`MY_GRIDSQUARE`). | `false` |
| `offMinutes` | The shortest off period, in minutes, for the on-time readout. | none |
| `bandChanges` | A list of band-change limits, described below. | none |
| `serialPerBand` | The Cabrillo `CATEGORY-TRANSMITTER` values, such as `TWO`, whose serial numbers count up on each band by itself. | one sequence for the log |
| `rules` | Which running of the sponsor's rules the file follows, shown in the dialog. | none |
| `parts` | The parts of the exchange, described below. A typed one is then checked. | none |
| `report` | Whether a signal report belongs to the exchange and the log file. | `true` |
| `placePoints` | Points by where the other station is, in place of `points`: `sameCountry`, `sameContinent`, `otherContinent` and, for two countries within North America, `northAmerica`. | none |
| `bandPoints` | Points by place on some bands, each `{ "bands": ["40M"], "points": … }` with the keys of `placePoints`, which holds on the other bands. | none |
| `bands` | The bands that count, such as `["160M", "80M"]`. | every band |
| `modes` | The mode groups that count: `CW`, `PH`, `FM`, `RY` or `DG`. | every mode |
| `notModes` | ADIF modes and submodes that never count, such as `FT8`. | none |
| `threeModes` | When `true`, FM counts as phone and RTTY as digital. | `false` |
| `dates` | When it runs: `{ "month": 6, "saturday": "4", "start": "1800", "hours": 27 }`. `saturday` is `1` to `4`, `last`, or `last-full` when the Sunday must be in the same month. | none |
| `onTime` | The most time on the air: `{ "categories": ["SINGLE-OP"], "hours": 10 }`. `overlays` names the Cabrillo `CATEGORY-OVERLAY` values it binds, such as `CLASSIC`. The shortest limit that binds is shown beside the time on the air. | none |
| `power` | Factors for the transmit power, of which an entry claims one: `{ "name": …, "value": … }`. | none |
| `objectives` | Objectives. The points are multiplied by the sum of those claimed, plus one. | none |
| `bonuses` | Points added at the end, each `{ "name": …, "value": …, "most": … }`. `most` is how many times it may be claimed. | none |

A multiplier `kind` is one of:

- `dxcc`: the DXCC entity;
- `state`: the US state, from the record or else from the received exchange;
- `grid`: the four-character grid square, from the record or else from the received exchange;
- `county`: the county in `CNTY` (ADIF writes `MA,Middlesex`; the state is left out), or else the received exchange;
- `country`: the country by the DXCC and WAE lists, as your country file has it;
- `zone`: the CQ zone in the received exchange, or else in the record;
- `section`: the ARRL or RAC section in the received exchange;
- `location`: a US state, DC, a Canadian province or territory, or another North American country;
- `prefix`: the prefix of the call by the CQ WPX rules, such as `K1` for `K1ABC` and `K4` for `K1ABC/4`;
- `exchange`: each distinct received exchange that is not only digits, such as an ARRL section.

A station on a county or grid line sends both sides, such as `ESS/MID` or `FN31/FN42`, and the contact counts for each.

`per` is `contest` (the default), `band` or `mode`: where the same multiplier counts again.

The score is the points times the sum of every multiplier's count. With no multipliers, the score is the points. The claims for power and objectives multiply that, and the bonuses are added last.

A part of the exchange is `{ "kind": …, "letters": …, "also": […] }`, in the order it is sent. `kind` is `class` (a number and one of `letters`, such as `3A`), `precedence` (one of `letters`), `check` (the last two digits of a year), `section`, `zone`, `serial`, `name`, `location` or `word`. `also` names values taken besides the list, such as `DX`. When a received exchange is short or wrong, Enter says what is wrong and logs nothing. Enter once more logs it as typed. A good exchange also fills the ADIF fields `CLASS`, `ARRL_SECT`, `CQZ`, `NAME` and `STATE` where they are blank.

`placePoints` and the `country` multiplier need a country file, and `placePoints` needs your station call. Until both are there, the contact logs with no points yet, and the score line counts it.

A band-change limit is `{ "categories": […], "transmitters": […], "perHour": …, "minutesOnBand": … }`. `categories` names the Cabrillo `CATEGORY-OPERATOR` values it binds, such as `MULTI-OP`; left empty, it binds every entry. `transmitters` does the same with `CATEGORY-TRANSMITTER`, such as `ONE`. `perHour` is the most band changes in one UTC clock hour. `minutesOnBand` is how long the station stays on a band before it may change again. Both categories come from the Cabrillo section of the Contest dialog, where a multi-operator entry also says which transmitter this computer logs for, 0 or 1. Each transmitter has limits of its own, and the number is written at the end of its Cabrillo lines. Before a contact would break a limit, the entry line says so. The contact still logs, because the sponsor judges the log.

An unknown key refuses the whole file, so a misspelt rule is never ignored.

The contests that shall come with the logbook later are [on a list](https://github.com/fathomradio/fathomlogger/issues/226).

## What the built-in definitions leave to you

- Bands above 23 cm are not bands of this logbook, so those contacts cannot be entered. Field Day counts them.
- Field Day: the 24-hour limit for stations that set up early, the GOTA station's own call and the free VHF station are not checked.
- North American QSO Party: the ten minutes on a band for a multi-operator entry are counted for each transmitter, so choose the transmitter on each computer. Two stations outside North America score as if one were inside. The 2027 rules want every exchange copied on the air, so use an offered exchange only as a hint.
- CQ WPX: set the exchange to send to `#`, and the number counts up through the whole log. For multi-operator entries with two or more transmitters it counts up on each band: choose the number of transmitters in the Cabrillo section before the first contact. Computers that [share the log over the network](field-sync.md#serial-numbers-in-a-contest) do not send the same number twice. For the Classic overlay, choose it in the Cabrillo section: the time on the air is then shown against its 24 hours. Contacts after that still count for the entry itself, and the sponsor leaves them out of the overlay's score. The rules do not say what a maritime mobile station is worth: it counts for its prefix and gets no points here. The sponsor works out the prefixes again from the calls.
- CQ World Wide: the 24-hour limit of the Classic overlay and the band-change rules for multi-operator entries are not checked.
