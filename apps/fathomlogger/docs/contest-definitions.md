# Contest definitions

A contest definition is a JSON file that tells FathomLogger how a contest scores. Load one from the Contest dialog with **Load definition…**. The window then scores, checks dupes and counts multipliers by the file, and a new contest needs no release.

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

A multiplier `kind` is one of:

- `dxcc`: the DXCC entity;
- `state`: the US state, from the record or else from the received exchange;
- `grid`: the four-character grid square, from the record or else from the received exchange;
- `county`: the county in `CNTY` (ADIF writes `MA,Middlesex`; the state is left out), or else the received exchange;
- `exchange`: each distinct received exchange that is not only digits, such as an ARRL section.

A station on a county or grid line sends both sides, such as `ESS/MID` or `FN31/FN42`, and the contact counts for each.

`per` is `contest` (the default), `band` or `mode`: where the same multiplier counts again.

The score is the points times the sum of every multiplier's count. With no multipliers, the score is the points.

A band-change limit is `{ "categories": […], "perHour": …, "minutesOnBand": … }`. `categories` names the Cabrillo `CATEGORY-OPERATOR` values it binds, such as `MULTI-OP`; left empty, it binds every entry. `perHour` is the most band changes in one UTC clock hour. `minutesOnBand` is how long the station stays on a band before it may change again. The operator category comes from the Cabrillo section of the Contest dialog. Before a contact would break a limit, the entry line says so. The contact still logs, because the sponsor judges the log.

An unknown key refuses the whole file, so a misspelt rule is never ignored.
