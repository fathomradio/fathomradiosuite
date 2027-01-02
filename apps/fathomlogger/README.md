<h1><img src="../../brand/logger.svg" alt="FathomLogger" height="56"></h1>

FathomLogger is the local-first ham radio logbook and shack command center in the [Fathom Ham Radio Suite](https://github.com/fathomradio/fathomradiosuite). The log lives in a SQLite file on the machine. Search, dupe checking, award progress, and contest scoring run without a network. LoTW, QRZ Logbook, ClubLog, eQSL, spot feeds, and callsign lookup are designed as optional sync targets that stay off until the operator turns one on.

FathomLogger shares the [suite UI contract](docs/shared-ui-spec.md) and station bus with FathomCW, FathomDigital and FathomModem. The bus lets them follow the same radio without opening its COM port twice. See the [suite map](https://github.com/fathomradio/fathomradiosuite#the-apps) for repository ownership.

This folder has the logbook engine, the command line and the desktop window. See [docs/roadmap.md](docs/roadmap.md).

- [Architecture](docs/architecture.md)
- [Roadmap](docs/roadmap.md)
- [Exchange and verify field contacts](docs/field-sync.md)
- [Shared UI](docs/shared-ui-spec.md)
- [Contributing](CONTRIBUTING.md)

## What the engine does

- Stores QSOs in SQLite with WAL, FTS5 search, and ordered schema migrations.
- Parses and writes ADIF 3.1.x, keeping application-defined and user-defined fields and the original text of a field that was not edited.
- Writes Cabrillo 3.0 for a contest export, and EDI files for the VHF contests that take them.
- Scores a contest in memory: by default a dupe is the same call, band, and mode, with multipliers by DXCC entity, state, or grid. ARRL Field Day, Winter Field Day, the North American QSO Parties, CQ World Wide and CQ WPX are built in: choose one and it fills in the dates, checks the exchange and scores by its rules. A [contest definition](docs/contest-definitions.md) file adds points by mode group, county and exchange multipliers counted per band or mode, other dupe rules, and rovers.
- Tracks DXCC, WAS, VUCC, WAZ, IOTA, and POTA activator and hunter credits.
- Classifies POTA (activator, hunter, park-to-park, two-fer / N-fer) and SOTA (activator, chaser, summit-to-summit).
- Merges spots from several telnet clusters, the Reverse Beacon Network, the POTA and WWFF sites and the Fathom apps on this computer, marks needed entities, and builds a one-click QSY. There is no feed for SOTA.
- Queues sync work with backoff, a lease so a dead worker is retried, and a conflict hold that does not retry itself.
- Shares rig state on a local bus and decodes WSJT-X UDP schema 2 and 3, including Logged ADIF.

## Find a contact

Use Ctrl+F in the desktop window or pass a quoted query to the CLI. Combine
ordinary words with exact filters. For example, `ridge band:20m mode:CW
date:2026-12-17 utc:19:44` finds matching contacts in that UTC minute.
Use `call:K1ABC` for the worked station, `station:N0CALL` for your on-air
call and `operator:K1AMXT` for the person operating. Dates and minutes also
accept `YYYYMMDD` and `HHMM`. Each filter can appear once. Empty or repeated
filters return no contacts. The window shows the newest 200 matches.

| Filter | Finds |
| --- | --- |
| `call:K1*`, `call:*/P` | Calls with any characters where the `*` is |
| `mode:phone`, `mode:digital` | Every voice or digital mode. `mode:FT8` finds one mode |
| `date:today`, `date:2026-12`, `date:2026` | Today in UTC, a month or a year |
| `grid:FN31` | Locators that start so, with every square of a contact on a grid line |
| `confirmed:yes`, `confirmed:no` | Confirmed by card, LoTW or eQSL, or by none. Name one with `confirmed:card`, `lotw` or `eqsl` |
| `dxcc:291`, `state:CT` | The entity number and state in the record. `dxcc:0` finds stations in no entity |
| `county:HARTFORD`, `county:CT,NEW_HAVEN` | The county, with `_` for a space |
| `park:US-9998`, `mypark:US-9998` | The other station's park, or yours. `summit:` and `mysummit:` do the same |
| `position:R01` | Contacts made at one radio position |
| `sat:yes`, `sat:no`, `sat:AO-7` | Contacts through a satellite, the others, or one satellite, with `_` for a space |

A contact whose entity comes from your country file and not from the record is
not found by `dxcc:`.

## Satellite contacts

Press **Satellite** in the top bar and name the satellite. The frequency at the
top is your uplink, and you can add the downlink. While Satellite is on, the
radio does not fill in the frequency, because its reading may be the downlink.
The name and frequencies stay for the next contact until you turn it off.

With FathomSatellite running `watch --publish`, the satellites above your
horizon appear as buttons while the name is empty. Pick one, and check that it
is the name your awards use.

The contact is saved with `PROP_MODE` `SAT`, `SAT_NAME`, `FREQ_RX` and
`BAND_RX`. The same station through another satellite is not a dupe. Open a
saved contact to add, correct or clear its satellite; clearing it removes the
satellite marking and changes nothing else.

## Activity

Turn on **Keep a history of spots, messages, frequencies, equipment events and file
transfers** in **Settings**, **Spots** to remember for 90 days:

- what your enabled spot feeds report;
- messages that call you, and what a decoder program or a voice key sent;
- where the radio stayed for 10 seconds or more, and for how long;
- when the radio, the station, its audio or its clock went away and came back,
  when the time limit or a stop ended transmitting, and when the antenna turned;
- which files FathomDigital sent or received.

This is noted while the Logger is open. **Activity** shows it together with your
contacts, or one kind by itself. It uses the log's search words, such as `call:K1ABC
date:2026-12-17`. The history stays in your logbook file and is never exported,
uploaded or shared. You can delete it without changing a contact. A contact's recordings can be
heard from its row, and a recording without a contact has a row of its own.

**Play back…** in the same window shows one UTC day of heard stations as it went: who was there
at each time, and how many on each band. Play it at 5, 15 or 60 minutes a second or move the
slider. Times without a station are passed over. It is a record, so nothing in it tunes the
radio, fills the entry line or logs. The Reverse Beacon Network is not in it, because its
reports are not kept.

**Stations I heard** and **Who heard me** in the same window ask PSK Reporter for
the last 24 hours. Your callsign is sent there when you press one. In December 2026
it answered with about one hour, so the window says how far back the reports go.
**Ask for both every 30 minutes** builds up a full day while the app is open. It is
off until you tick it. The reports are kept for 90 days, whether or not you keep
spotted stations, and never become contacts. PSK Reporter wants five minutes
between questions, so the app waits that long.

While a station runs, the list of changes on its panel also gets each spot alert of this log,
and how many contacts an upload service took or refused.

## Parks and summits

A spot whose comment names a park or summit shows the reference and whether you
worked it before today or today, by the UTC day. A park counts again on another
band or mode, or with another activator. Names come from the park and summit
lists you imported. **Parks and summits** above the list hides the other spots.
**Draft** fills in the reference for you to check.

A World Wide Flora and Fauna (WWFF) area, such as `KFF-9998`, is known by its form. It is
marked as new or worked, can be logged under **Their ref** or **My ref**, and is written to
ADIF as `SIG`, `SIG_INFO` and `WWFF_REF`. Several are separated by commas. **Rules…** has
**WWFF areas** among what to hunt. For their spots, turn on the WWFF site in **Settings**, **Spots**: see
[Stations at parks](#stations-at-parks). There is no list of WWFF areas in the app, so a spot from
elsewhere shows a name and a place only for an area that the WWFF site has named.

A park reference needs the word POTA in the comment, or the prefix `US-` or
`CA-`, because some radio models look like references. A station that spots
`QRT` leaves the list.

## Hunt, watch and ignore

### Which station to try next

The line **Next** above the list names one station and says why. **Select** marks it in the
list, and **Skip** leaves it out for 10 minutes. It only suggests: it does not tune, fill
the entry line, transmit or log. A station that is calling you comes first. Otherwise it is one
that the log needs or that you watch, among the spots shown.

Three columns, off at first, show what it goes by:

- **Chance** is how likely the station is to hear you. It is better when it heard you in the
  last hour, when your own receiver hears it, or when it was reported from your CQ zone. It is
  worse when your receiver hears five others on that band and kind of mode but not this one,
  when the signal is weak, when the call is doubtful, or when the station has moved. Without
  any such sign it stays empty.
- **Callers** counts the stations that your decoder read calling it in the last 2 minutes.
  For CW and phone nobody can count them, so it says **may be busy** when the comment speaks
  of a pileup or split, or when three people reported it in 10 minutes.
- **Rank** puts these together with what the log would gain, from 0 to 100. Point at the
  number for the reasons. A quieter station goes before a busy one of the same worth.

These are rules of thumb from the spots alone, not a propagation forecast.

**Heard by me first** puts what the other Fathom apps heard in the last 15 minutes before the rest.

### Scan the stations worth trying

**Scan these stations** goes round the spots shown, the best rank first, and turns the dial of
the station's radio to each. Open it, choose how long to listen, and press **Start**.

- It leaves out stations that are worked, doubtful, moved, very weak or not likely to hear
  you. It goes to needed and watched ones only, unless you change that. **Only heard here**
  keeps to what the other Fathom apps heard in the last 15 minutes.
- It waits when an app decodes the station there, and marks it in the list. It goes on after the time you chose, or
  when you press **Continue scan**.
- With a call in the entry line it waits, and goes on when you log or clear that.
- Digital stations on one channel are one stop, for at least two periods.
- It ends when anyone turns the dial, when the radio does not answer, and before anything
  transmits. A program that is set to transmit, such as WSJT-X with its transmitter enabled,
  keeps it from starting. It never transmits and never logs, and it does not start by itself.

With several radios on this computer, each with a station of its own, every one that runs has a
start button. The scans share the round, so no two radios go to the same station at once, and
one can go on in the background while you work with another. A second radio needs an app of its
own that listens to it, such as another FathomCW, or it only steps. A call in the entry line
holds the scan of the logger's own radio only. A radio that follows another one's dial cannot
scan.

When somebody stops the station, in an app or on a phone, every scan and a repeated CQ end here,
and nothing starts them again by itself.

**FathomSDR** can listen in the background. With `fathomsdr hunt` running on this computer, its
receiver listens at all listed stations in its piece of the band at once, while your radio stays
where it is. The round then leaves out the ones where it hears nothing now. **Scan these stations**
says how many have a signal, and you can turn this off there, for example when that receiver has a
worse antenna. It covers CW, SSB, AM, FM and RTTY. It knows that a signal is there and not whose it
is. See [how to start it](https://github.com/fathomradio/fathomradiosuite/tree/main/apps/fathomsdr#hear-where-the-loggers-stations-are-on).

To stop at any signal on frequencies you keep, use the scan on the Station page.

**Rules…** above the spot list sets what it marks and hides.

- **Show** sets how long a spot stays, up to an hour, and hides beacons or spots
  of your own call. **Only** keeps to stations that call a general CQ, are not in
  your log, gave a grid, or heard you on the same band in the last hour, and **From** to other entities or your own. A closing
  73 can count as a CQ, and contest stations can be hidden. Watched stations and new parks and summits stay.
- **Hunt** picks what counts as needed: entities, states, grids, CQ and ITU zones,
  continents, prefixes, islands, parks, summits, or this year's CQ DX Marathon.
  Count over the whole log, by band, by mode group, by single mode, or by band
  and mode, until worked or until confirmed. The badge says why, such as `new grid on 20M`.
- **Watch** marks stations by call, park or summit, grid, entity, spotter or
  comment. Give a watch a name and a last day if you like.
- **Ignore** hides a call, entity, zone, grid or spotter, a CQ directed to
  others such as `CQ DX`, or every spotter on a
  continent or in a CQ zone. The count of hidden spots stays visible.

**Own rules for…** gives a band, a feed or kinds of mode their own set, which starts
as a copy. A spot follows the first set that covers it, or else the usual rules.

Select a spot first to watch or ignore it with one click. Rules stay on this
computer and never change the log. **Follow radio** above the list keeps it to
the radio's band and kind of mode.

**Band activity** above the list shows a bar for each band with how many stations are
spotted on it now, with those that your own Fathom apps heard apart from the other feeds.
The mode, feed and rules count, and the band filter does not. Press a bar to see only that
band, and again for all.

**Heard around you** beside the bars adds what receivers in your grid square reported to
PSK Reporter in the last 15 minutes. It is off until you tick it, asks every five minutes
while the bars are shown, and tells PSK Reporter only your square. Nothing of it is kept.

**Settings** has 30 themes, kilometers or miles, and the size of the window's contents, which Ctrl with
+, - and 0 changes too.

## In step with the other Fathom apps

A station that you draft, tune to or look up here is told to the other Fathom apps on this
computer. In **Settings**, **Spots**, turn on **Fill in the station I select in another Fathom app**, this
works the other way too: the call goes into the entry line, unless you have started one. It
never tunes, sends or logs, and it stays out of an unassisted entry.

The [Station page](https://github.com/fathomradio/fathomradiosuite/blob/main/docs/station-api.md#station-panel)
keeps a theme and units for all apps. **Use station settings** in **Settings**, **Display** takes them.

## The entry line

**Settings**, **Entry and messages** shows, hides, orders and sizes the boxes. Tab
follows the same order. A hidden box shows itself when it holds something that
would be logged, so nothing is saved unseen.

## Confirmations

**QSL** has two ways to bring in confirmations from LoTW or eQSL:

- **Download new** gets what came in since the last time, with your account at the
  service. Type the user name and password once. They go to this computer's
  password store. The first download gets everything, and so does **Download all again**.
- **Open file…** reads a report you downloaded yourself.

Nothing is fetched before you press the button, and the line below it says when it
last worked and why the last try failed. A report that breaks off changes nothing.

A report marks your contacts as confirmed and lists what is not in your log. A report
matches a contact with the same call, band and kind of mode within 30 minutes.

A report can place a station somewhere other than your log does. Your log keeps
what you logged. In **Awards**, open the counting line and choose whose place
counts: your log, the newest report, LoTW, eQSL, or your log with gaps filled in.

## The contact form

Double-click a contact in the log, or press Enter on it, to correct it. The
form has three tabs: the contact, more about the other station, and your own
station. **Fill in from my profile** fills your empty station fields. Values are
checked when they change, and fields the form does not show stay as they were.

## First steps

**Set up logbook…**, in an empty log, under **Tools** and in **Settings**, **Station**, lists what makes
the logger more useful: your call and grid, a radio, decoders, earlier contacts, a
country file and a backup. Each says whether it is set and works, and has a button
to where it is done. None is needed to log a contact.

## Totals

The line above the log counts its contacts, those of today (UTC), those confirmed
by card, LoTW or eQSL, and the entities worked, and beside them the stations and
entities heard now. Press a number for the list behind it. A press on an entity
heard points out its spots.

**Last** is the last contact by its time, with the reports sent and received, the
entity from your country file, and the distance and bearing when both grids are
known. When a search holds the log back, the line says so, and **Show all** ends it.
That deletes nothing. Neither does **Clear** above the spots, which forgets only
what was heard.

Press the clock to see the time here. Contacts are always logged in UTC.

## Several panels at once

**Layout…** shows the log, the map, spots, band activity, decodes, alerts and
confirmations side by side, on the left, in the middle, on the right, at the bottom,
floating over the others or in a window of their own. Without it, the log or the map is shown, with the spots
beside the log.

- Pull the border between two parts to change their size, and the heading of a
  floating panel to move it. The arrow keys do both. A floating panel is resized at
  its corner.
- Pull the heading of a panel to another part, or beside another panel. A box shows
  where it will stand, and Escape leaves it where it was. The heading also has a list
  of the places, and it rolls the panel up or hides it.
- **Own window** puts a panel on another screen. It is still a part of Fathom Logger:
  it goes back when you close it, and closes with the app. After a start, press
  **Open it** once, because a window may not open by itself. The keys for the whole
  app, such as Escape to stop sending, work there too.
- Alt+W goes to the next panel, and Alt+Shift+W to the one before.
- **Alerts** keeps the last 100 since the window opened. **Confirmations** shows how
  many of what you worked for each award is confirmed, and what your logging services
  have taken.
- **Buttons at the top** can be put in another order or hidden. Layout…, Help and
  Settings stay.

Everything is kept for the next start. **Reset panel layout** and **Reset toolbar** put it back. None of it needs an account or the internet.

## The log list

Choose a heading of the log to sort by it, again to turn it around, and once
more for the newest first. The whole result is put in order, and the first 200
are shown. **Wanted** in the QSL column marks a contact whose confirmation would
be your first for an entity, a US state or a CQ zone. `confirmed:wanted` lists
them.

In **Awards**, the Needed list sorts the same way, finds a row by name, and opens
the contacts of a row in the log. Searches such as `cqz:5`, `cont:EU`,
`province:ON` or `prefix:K1` do the same, and use your country file where a
contact does not say.

## Award goals

**Awards**, then **Goals**, follows as many goals as you like, such as 100
entities, or 50 states on 20M. Each shows what is worked and confirmed and what
counts toward it. A goal can be for one band or kind of mode. Pause or remove
any of them. A spot says which goals it would bring closer, such as
`for 50 US states on 20M`. To hunt only your goals, leave just **Award goals**
ticked under Hunt in Rules. A goal is your own count, not an
application to a sponsor.

## Columns

**Columns…** above the spot list chooses the columns, their order and color.
Choose a heading to sort by it, again to turn it around, and once more for the
newest first. The call always stays in view.

## Alerts

**Alerts…** above the spot list says so when a station worth working appears.
Alerts are off until you turn them on.

- Choose watched stations, anything never worked before, other needed stations,
  and parks and summits. Each has its own sound.
- **Needed countries where you are heard now** waits until a station in the country of
  the spot reported hearing you on that band within the hour. It goes by the reports this app
  has kept: turn on **Ask for both every 30 minutes** under **Activity** for it. A station that
  already alerted for another reason alerts once more then. It needs the country file.
- While **My ref** says you are at a park or summit, another activator gives an alert of
  its own: park to park or summit to summit.
- **Highlight** puts a bar beside a spot in the list and band map, for the same
  kinds. It also works with alerts off, and a band or mode can have its own.
- A notice in the corner gives the time, station and reason. Speech is
  there where the computer has a voice of its own. Online voices are never used.
  Choose the voice, its speed, pitch and volume, and whether calls and grids are
  read letter by letter or as Alfa, Bravo, Charlie. **Speak** plays an example.
- **Mute every sound**, or Alt+N anywhere, silences alerts, speech and the sound of a
  logged contact until you take it off. A **Muted** button shows it meanwhile. Notices
  still come, and what you play back from the radio is still heard.
- **Sound when a contact is logged** plays two short notes, also with alerts off. It is
  off until you turn it on.
- **Play sounds on** chooses the output for alert sounds. Without a choice they use the
  computer's usual output, as speech always does. The radio's sound card, as chosen for
  recordings or used by the station's voice sender, is refused, and an output that is gone is told and not replaced by another.
- When a sound output of the computer comes or goes, a notice says so, because
  alerts could then play into the radio.
- **Own sound…** uses a sound file of yours, up to 400 kB, kept on this
  computer. **Library…** has 270 sounds the app makes itself, from a tune, a voice
  and a height. **Say** sets your own words, such as `{call} on {band}`.
- **Show** on a notice selects the spot. It does not tune or fill the entry line.
- **Center the open map on the station** moves the map to it when one is open.
- **Choose a script…** starts a program of yours for alerts and gives it the spot
  list as JSON. See [Alert script](docs/alert-script.md).
- A station alerts once on each band and mode, or again after a time you set.
  **Reset** lets every station alert again.
- Alerts can cover every band, the radio's band, or its band and kind of mode.

Ignored and already worked stations and your own call never alert. An alert never tunes the radio
or changes the entry line.

## Sending to LoTW

LoTW takes only signed contacts, so ARRL's TQSL program sends them. Install TQSL
and set up its certificate and station location first.

1. In **Settings**, **Online services**, turn **LoTW** on. New contacts wait in its queue,
   and **Queue earlier contacts** adds the ones already logged.
2. Type the name of the station location as TQSL shows it, and the call it is for.
   If TQSL was not found, **Choose…** picks it.
3. **Send now** has TQSL sign and upload up to 5,000 waiting contacts.

Only contacts made as that call are sent. The others stay in the queue. Contacts
LoTW already has count as sent. If LoTW cannot be reached, they stay queued. If
TQSL refuses some, the window gives its reason and **Retry failed** queues them
again. The Logger never sees your certificate or its password.

## Sending to QRZ, Club Log, eQSL and HRDLOG.net

Switch the service on in **Settings**, **Online services**, enter your callsign and its
key, press **Save**, then **Send now**. Nothing is sent before you press it, unless you
switch on **Send automatically**.

| Service | What to type | Where it is |
| --- | --- | --- |
| QRZ Logbook | Logbook API key | Your logbook's settings on QRZ. Needs a QRZ subscription |
| Club Log | API token | Settings, API on Club Log. Not a test token |
| eQSL | Your password | Add the QTH nickname if one call has several accounts |
| HRDLOG.net | Upload code | The email you got when you registered |

- Keys and passwords go to this computer's own password store: Keychain on macOS,
  Credential Manager on Windows, or the Secret Service on Linux. They are never
  in the logbook, a settings file or a backup. **Remove** deletes one.
- **Check** asks QRZ or Club Log whether the key works, and sends no contact.
- Only contacts made as that call are sent, 500 at a time, or 5,000 for Club Log.
- A contact the service already has counts as sent. A wrong key or a service that
  is away stops the sending and keeps the contacts queued. A refused contact is
  shown as failed with the service's own reason.
- A corrected contact is changed on Club Log and HRDLOG.net. QRZ and eQSL may keep
  the first version, and the window then says to correct it there.
- Notes, comments, addresses and exact positions are not sent. A QSL message is.

There is no upload to POTA. Save the file for each park and day, and upload it on the
POTA site.

### By itself, and by file

- **Send automatically** is off for every service. Switched on, contacts go out every
  5 minutes, or every 30 for LoTW, while the Logger runs. Each waits at least two
  minutes first, so you can correct a slip.
- Without a network it tries again later. A password that is not accepted, or
  several refusals in a row, stops it. Correct that and press **Send now**.
- **Show waiting contacts** lists the contacts a service does not have yet.
- **Export as ADIF…** writes them to a file to upload yourself. The queue stays as
  it is until you press **Mark … as uploaded**.

## Callsign lookup

**Settings**, **Online services**, **Callsign lookup** shows who a station is under the entry line.
Every service starts off, and you choose the order.

| Service | Covers | Needs |
| --- | --- | --- |
| QRZ | Worldwide | Your QRZ user name and password. An XML subscription for full details |
| HamQTH | Worldwide | A free API key from your HamQTH settings, under Apps and API keys |
| Callook | US calls, from the FCC | Nothing |
| US and Canadian call lists | Kept on this computer, for use offline | Download them in **Settings**, **Online services**, see below |

- A later service is asked only for what is still missing, and never mixes in a
  place that contradicts the first. Your own log is the last backup. **Last time**
  shows what it has at once, also offline.
- A call is looked up when you leave the call box, or with **Look up**. Answers are
  kept for 30 days before a service is asked again, and older ones still show offline.
- Two more switches, both off, fill new contacts: one for name, town, state and
  county, one for the grid. Only blanks are filled, never in a contest. A portable
  call, a park or a summit gets the name only, and so does anything from your own
  log. `APP_FATHOMLOGGER_LOOKUP` in the contact says what was filled and by whom.
- A contact logged before the answer arrives is not filled in.
- **Alt+L** looks any call up without touching the entry line. A spot's menu and an
  opened contact do the same.
- Another Fathom app on this computer can ask who a station is when you press its
  **Look up**. It gets the name, the town and state, and the grid, and never the street
  address or a position. The services you turned on here are asked, and no other.
- **Correct contacts**, **Fill in from lookups** looks up the contacts the log shows and fills
  blank names, with town, state, county and grid as separate choices. The place is
  today's, so it can be wrong for an old contact. Contest contacts are left alone,
  and each contact's history shows what changed.
- A grid that is only the middle of a country or state is ignored. One worked out
  from an address is cut to four characters.

## Stations your decoders hear

With **Spots from the other Fathom apps on this computer** on in **Settings**, **Spots**, what WSJT-X and similar programs
decode joins the spot list. The station service passes it on, so both must run.

- A line above the list says what each program is sending or set to work. Untick a
  program to leave its stations out.
- A station that calls you says **calling you**, and the one a program is set to says
  **working**. Neither is ever hidden by a rule. **Alerts…** can sound for callers.
- **Columns…** has signal, time error, audio frequency, whom the station calls, its
  turn, its age, and the last report it gave you. **Rules…** can limit decodes by
  signal, time error and audio range, and watch for a called station or a message.
- **Heard…** lists every station decoded since the window opened, with its last
  messages. It is not the log.
- The app only listens to these programs. It never answers a station through them.

## Stations at parks

**Settings**, **Spots** can add the stations on the air from parks now, from the Parks on the
Air site. It is off until you turn it on. The app then asks for the site's public
lists every two minutes, and sends nothing about you.

- They join the spot list with the park's name and grid, and leave when the site no
  longer lists them. A station also decoded here stays, and keeps its park.
- **Parks…** above the list shows the visits planned for the next week. A station
  heard without a park during its plan says **planned** beside it.
- There is no such feed for summits. The Summits on the Air site does not allow apps
  like this one to use its live service.

**Nature area activations** in **Settings**, **Spots** does the same for the World Wide Flora and Fauna
program. It is off until you turn it on. The app then asks for the public list of its
[Spotline](https://wwff.co/spotline/) every two minutes, which the program offers to other
programs, and sends nothing about you. Only the newest report of a station counts. One that
says QRT, or that is an hour old, takes the station off the list. The visits that WWFF
activators plan are not shown.

## Alerts on your phone

**Alerts…** above the spot list can also send spot alerts to a phone, through
Pushover, ntfy or both. Each is off until you add an account and switch it on, has
its own choice of feeds, and has **Send a test**.

- Pushover needs its app, an account and an application token of your own.
- ntfy is free and needs no account. Anyone who knows the topic can read it, so
  choose a long one.
- Only the line of the alert is sent. Alerts within a minute go as one message. One
  that cannot be sent for ten minutes is dropped.
- The keys stay in this computer's password store. A refused key stops the service
  until you correct it.

## Activations

While **My ref** names a park or summit, a line under the entry line counts today's
contacts there, by the UTC day and your station call. A repeat of a station on the same
band and mode is not counted, and a station that moved to another park counts again. The
line also gives the pace of the last hour. The day starts over at 00:00 UTC, and the line
says so in the last hour.

**Activations…**, there or under **Tools**, lists every activation in the log with its
records.

- Type how many contacts you want from a park and from a summit to see what is left and
  how long it takes at this pace. The number is yours. The program's own rules say how
  many it needs.
- Check the lines you want and press **Save**. Each park and day gets an ADIF file with
  that park alone as yours, so a contact made from two parks is in both files. It names
  contacts without a band or a mode, and repeats. A file that is there is not replaced.
- Nothing is uploaded, and the log keeps what it has.

**Field mode** in the same window is for the two ways to work:

- **Activating** asks once when a contact has no **My ref**.
- **Hunting** lists only stations at a park or summit that you have not worked there
  today, and asks once when a contact has no **Their ref**, or when **My ref** is filled in.

Press Enter again to log such a contact as it is. The mode never tunes or sends.

**Near me…** beside it lists the parks and summits around your GPS position, or your
profile's grid, from the lists you downloaded in **Settings**, **Online services**. It works without the
internet. Tick the ones you are at to fill in **My ref**, with several parks for a visit
that counts for more than one. While you are at a park and another one is within 10 km, a
button says so. A list has one point for a park and not its border, so look at the park's
own map. The offline map shows the listed places around you too: open **Map options** there
and choose a distance. A filled mark is a place in your log.

**Battery** says how long the battery lasts. Type the percent its meter shows. A second
reading ten minutes later gives the use so far. Until then it goes by a capacity and an
average current you type. No battery is read by the app, and it can give out sooner.

## Lists of users, calls, parks and summits

**Settings**, **Online services** can download eight public lists and read one of your own: LoTW users, eQSL members (AG), Club Log
users, parks, summits, US calls (FCC), Canadian calls, and the counties of each US
ZIP code (Census Bureau). Each is fetched from its own site when you press
**Download**, or read from a file you already have, and kept on this computer for when
you are offline. Tick **Download again each week** to keep one fresh. Nothing about you
is sent.

- The entry line shows how a station confirms and when it last uploaded, and the
  name, height, points, region and grid of its park or summit with your history there.
- **US calls** is a download of about 190 MB and is kept as about 40 MB: name, town,
  state, ZIP code and class of each active license, never the street. The lookup uses
  the call lists after the services and before your own log, so it works offline.
- With **US counties** too, a US call gets its home county. A ZIP code can be in
  several counties. Then all of them are named, until a lookup service settles it.
- Spots can show **State** and **County**, and the hunt can include US counties. A
  spot rarely says where a station is, so both are marked as its home: "new county, at
  home", or "new county, perhaps" when it could also be one you have. A portable call
  or a station at a park or summit gets none. No spot is looked up online by itself.
- **Rules…** can keep the spot list to stations that use LoTW, with a recent upload
  if you like, use eQSL, or take card requests. The **Confirms by** column shows them.
- A spot with no grid is placed by its park or summit, and says so.
- **Parks you hunted** is your own list. Sign in to the Parks on the Air site, open
  **My Stats**, press **Export CSV** beside **Hunted Parks**, and pick that file here with
  **Open file…**. A park in it is no longer marked as new, also when it was logged
  elsewhere, and the entry line says how many contacts the site credits. The file names no
  band, so a hunt by band or mode still goes by your log. Your log and awards do not
  change. Read a newer file to replace the list.
- An opened contact with a station that takes requests through Club Log's OQRS has
  **Ask for a card…**. It opens Club Log in your browser, where you ask yourself.

### Contacts made as another call

A service knows one call for each account. Under its settings, **Contacts made as
another call** adds the account of a club call or a portable one, up to 20: a key or
password, or for LoTW the TQSL station location of that call. **Send now** goes
through them in turn, and each contact goes out only with the account of the call it
was made as. Confirmations are fetched for the usual account.

## Other logging programs

**Tools**, **Other logging programs…** tells programs such as a contest logger
about each contact that is new in this log, as it is logged.

- Add the program by name with the address and port it listens on. Many listen
  on 2333 for ADIF. It can be on this computer or your own network, never beyond,
  and starts switched off.
- **ADIF text** suits most programs. **As WSJT-X does** suits those that already
  take contacts from WSJT-X.
- **To DXKeeper** and **To N3FJP** hand the contact over TCP, the way each program's
  maker describes. The usual ports are 52001 and 1100. In N3FJP, switch on
  **Settings**, **Application Program Interface**, **TCP API Enabled**. DXKeeper is
  never asked to upload anything. Any other program that takes ADIF by UDP, such as
  Log4OM, works as **ADIF text**.
- Choose all contacts, only those of a contest, or all but those.
- Each contact goes out once. Imports, corrections and deletions do not. Contacts
  that WSJT-X logged are left out unless you ask, since WSJT-X can send them itself.
- UDP gives no receipt. The window counts what was sent, and says when nothing
  listens on this computer. **Send the last contact** tries it.

### Contacts from N1MM Logger+

The same window can take contacts from N1MM Logger+ on this computer. It is off
until you switch it on.

- In N1MM, open **Config**, **Configure Ports**, **Broadcast Data**. Tick
  **Contacts** and **Radio**, each to `127.0.0.1:12060`. If another program
  already listens on that port, choose another in both programs.
- Each contact is stored once, however often it is heard. A correction in N1MM is
  made here too, as a revision that can be undone. What only this log has, such as
  a park, stays.
- A contact deleted in N1MM stays here, and you are told.
- N1MM keeps the radio. Its frequency and mode fill the entry line only while the
  station has no radio of its own.
- These contacts are not passed on to your other programs unless you ask.
- Contacts made while this app was closed are not sent again by N1MM. Export them
  as ADIF there and import that file here.

### The radio of another program

When N3FJP or DXLab Commander holds the radio, **Follow the radio of** connects to
that program. It is off until you switch it on, and opens no port the program uses.

- Its frequency and mode fill the entry line while the station has no radio.
- With **Let a spot I pick tune it**, off at first, `Ctrl+Enter` on a spot tunes that
  program's radio. Commander is asked first whether the radio transmits.
- N3FJP can also get the spot's call in its entry box, and contacts entered there can
  be stored here. It tells the call, band, mode and time, but no reports. A digital
  contact that comes without its mode is named and not stored.

### Where a spot goes

Under the spot controls, a line says what `Ctrl+Enter` does with the picked spot:

1. It tunes the station's radio. A decoded signal is found where the decoder's dial
   was, and digital modes use the radio's data mode. Until the new frequency has
   been read back, Enter saves nothing and says so.
2. With none, it tunes the other program's radio, when you allowed that.
3. With neither, it fills the call in at a decoder program on that band and mode, such
   as WSJT-X. That program sends nothing until you start it there. One that is set to
   transmit is left alone. It must accept UDP requests, and needs station API 1.12.
4. Otherwise it copies the spot to the entry line, and the line says why each of the
   others could not be used.

With several decoder programs, **Follow the one that transmits** under their names puts
that one first. While no radio is open, the entry line takes its frequency and mode. The
last one that transmitted stays until another does. It is off until you turn it on.

**Fill in at** the decoder is also in a spot's menu when the radio is here.

## Log files and backup

**Tools**, **Log files and backup…** keeps a second copy of new contacts and
reads the logs of other programs.

- **Backup.** Each contact is added to `fathomlogger-backup.adi` as it is
  logged, beside the logbook or in a folder you choose. A memory card is safer.
  If it cannot be written, the contact is still logged and the window says so.
  **Restore missing contacts…** restores contacts the log lost, never ones you
  deleted.
- **Logs of other programs.** Logs of WSJT-X and JTDX are found by themselves,
  one for each named instance, and any ADIF file can be added. A loaded file
  marks what is worked in the spots. Its contacts join your log only when you
  add them. The logger never writes to these files.
- **Your logbook at QRZ or Club Log.** **Download my QRZ Logbook** and **Download my Club Log** keep a whole copy on this computer, which works like any other log file and
  offline. A copy comes whole or not at all. **Download again** replaces it, and
  **Delete this copy** removes it. Both use the account you saved for uploads, and
  QRZ asks for a subscription.

## Phone contacts

**Start phone contact**, or Alt+P, keeps the radio's frequency and the time while you
talk, also when a CW or digital app is open. Correct the start, end, band, mode
or submode before you log it. Times can show in UTC or local time and are always
logged in UTC. Choosing another band clears the frequency, and the contact is
then logged with the band alone.

## Voice

**Tools**, **Voice recording…** listens to the radio through its sound card. It is off until
you switch it on, and it only receives.

- Choose the radio's sound card and your own speaker. The last 1 to 10 minutes stay in
  memory. Beside the entry line, **Hear 10 s again** and the buttons beside it play them back,
  and a meter says whether the level is good, too quiet or cut off.
- Playback goes to your speaker only. The radio's card, and any card the station plays
  to its radio on, is refused, since a radio with VOX would send what you hear. Do not
  choose another card that feeds the radio.
- With two radios on two sound cards, **A second radio on the other ear** puts the first on
  the left ear and the second on the right, or the radio you type for on both. While one
  sends a message, both ears hear the other. The second radio is only played: the last
  minutes and all recordings are of the first.
- **Keep the last minute** saves a recording. **Keep the sound of each phone contact I
  log** does it for each contact, from a little before its start. An opened contact
  shows its recordings.
- **Contest recording** writes everything the radio's sound card gives, one WAV file an
  hour, until you switch it off. CQ World Wide asks for one from single operators who compete
  for a top five place, with what was sent as well as received. Your own signal is only in it
  when the radio puts its monitor or sidetone into that sound, so listen to a minute of it
  before the contest. Both ears share one channel. An hour takes 58 MB. It goes on after a
  restart, says how often it broke off, and ends after 60 hours. The files are never deleted
  for you.
- **Recordings of all Fathom apps** lists what every Fathom app recorded on this computer,
  such as a satellite pass. It finds by call, satellite, mode or date, and shows the file.
- Recordings are deleted after 30 days, or as you choose, except those with **Hold**.
  They stay in a folder beside the logbook. Backups, shared logs and uploads leave them
  out. In some places you must tell the other station that you record.
- **Write down** has a program of yours turn a recording into text, on this computer.
  Choose whisper.cpp's `whisper-cli` and a model for it, or any program that takes a
  file's name and prints the words. Calls, a report and numbers found in the text are
  offered. Nothing is filled in until you press one.
- Each operator has a microphone, gain, and tone settings. **Record** checks the
  microphone and makes the messages the phone function keys name, such as `cq`. The
  quiet around a message is cut off.

The logger never keys the radio. The station's voice sender does, `fathom-voice` from
[fathom](https://github.com/fathomradio/fathomradiosuite/blob/main/docs/station-api.md#voice-sending).
It comes with Fathom Station. Under **Voice sender** in the voice panel, choose the sound
card that feeds the radio and press **Start voice sender**. It never starts by itself, and
it ends with the logger. Make the first transmission into a dummy load.

- A phone key can join recordings: `exchange {EXCH}` plays your `exchange` recording and
  then says the serial number or exchange, and `{CALL}`, `{MYCALL}` and `{RST}` work the
  same way. Record the digits as `n0` to `n9`, the letters as `a` to `z`, and `slash`. The
  voice panel offers the names your keys need, one after the other. A recording named after
  a whole exchange, such as `ma`, is used in place of its letters. Nothing is sent while a
  recording is missing. This needs a station and a voice sender with API 1.48.

- On phone, F1 to F8 ask for the operator's own recording. **Stop**, Esc or a change of
  operator ends it. So does a change of band or mode at the radio. Nothing resumes.
- **Start voice keying** lets your voice key the radio (VOX), with the level and hold time
  from the voice panel. It goes off when you switch it off, change the operator, band or
  mode, close the window, or lose the station or a sound card. It also goes off after an
  over of 90 seconds.
- **Turn on the talk key** puts your microphone on the air while you hold a key, a foot pedal
  that types a key, or **Hold to talk** on the screen. Choose the key in the voice panel.
  Letting go unkeys, and so does another window in front, Esc, or a logger that hangs for
  a second. The radio stays audible while the key is up. The logger's window must be in
  front. This needs a station and a voice sender with API 1.27.
- A foot pedal or a Stream Deck that types F1 to F8 sends those messages.
- With `--monitor`, the voice sender plays a message on your headphones while it goes out.
- While voice keying is on, or the talk key is held, this computer is silent: no replay, no monitor and no alert sounds,
  since your microphone could send them. A receiver's own speaker could still key the
  radio, so use headphones.

## Contest mode

Start a contest under **Contest** first, with your exchange. Then **Contest mode** under
the entry line makes Enter work through a contact, one step for each press. It is off
each time the logger starts.

| | Run: you call CQ | Search: you answer |
| --- | --- | --- |
| Call field empty | F1, your CQ | Nothing |
| A call, nothing sent yet | F2, their call and your exchange | F4, your call |
| Exchange not copied | F8, asks again. F2 when you corrected the call | F4 again |
| Exchange typed | Logs, then F3, your TU | Logs, then F2, your exchange |

- The line beside the buttons says what Enter does next. `Alt+R` changes between Run and
  Search. Each has its own F1 to F8, in **Settings**, **Entry and messages**.
- Nothing is sent when the contact is not saved, such as a dupe or an exchange that the
  contest cannot read. `Shift+Enter` logs and sends nothing.
- When you corrected the call after sending the exchange, the TU begins with it.
- With **Keep correcting the call while its message is sent** in **Settings**, **Entry and messages**, a CW
  message follows the call while you finish or correct it, so you can start to send before
  you copied all of it. What went out stays: when the change comes too late, or needs more
  than about a second and a half longer, the message goes on as it was, and the line below
  says so. Only typing changes a message, never a click on a spot. It is off until you turn
  it on, and needs a station with API 1.44 and a FathomCW that knows it.
- **Repeat CQ** sends the same CQ again after a pause of 1 to 15 seconds, also after each
  contact. It stops when you type, press Esc or a function key, open another view, or
  change frequency, mode or operator. It also stops when the station or the sender says
  no, and after 30 CQs without a key press. Only a key press starts it again.
- `Page Up` and `Page Down` in the entry line change the speed of CW messages by 2 wpm.
  `Ctrl+K` opens a line for a text that no key has. Enter sends it, in CW, RTTY and PSK.
- In RTTY, PSK, MFSK, Olivia, Contestia, MT63 and the like, F1 to F8 and Enter send the
  **Digital** messages through FathomDigital, and so do QTCs. Choose the same mode there and
  press **Allow remote transmitting**. It refuses a text that is meant for another mode. A
  new press ends the text that is still going out. When the radio only reports a data mode,
  enter the mode once: in a contest it stays while you turn the dial.
- FT8 and FT4 messages have a fixed form, so they are sent from FathomDigital's window.
- A call or exchange that you click in FathomDigital goes into the entry line.
- It never picks or answers a station, tunes, or logs without your key press. The rules of
  these contests do not allow an unattended station, so stay at the radio.
- CW needs FathomCW with transmitting allowed, phone the voice sender, and digital modes FathomDigital. The repeated CQ
  needs a station with API 1.35 and a sender that says when a message ended.

While a contest is set up, the spot list, tiles, band map, map and alerts show what a station
brings to the contest and not to your whole log: worked before means a dupe there, and needed
means a new multiplier, such as **new zone**. It is worked out from the call, your country
file and what the spot says, since the exchange is not known yet. A state that comes from a
home address says **at home**. After the contest the needs of your log come back.

The waterfalls of the other Fathom apps mark the stations of your spot list, up to the 200
nearest the dial, with whether each is new or needed and its park or summit. The list goes
only to the station on this computer, and what your rules hide is not on it.

**Unassisted**, beside the score, is for entries that may not use spots or a CW decoder.
While it is on, this window shows no spots and no Activity, and FathomCW hides its spots
and what it copied. The other apps hear it through the station, from API 1.36. It stays on
through a restart. Switching it off asks first, and the Contest dialog lists each change
with its time, so the Cabrillo header can say truthfully whether the entry was assisted.
It does not cover other programs, a web page or another computer.

A contact that FathomDigital sends to the logger brings its contest exchanges along.

The Contest dialog shows the score by band. With a goal of contacts and an end, the line under
the entry says how many an hour are still needed, and how many contacts a new multiplier is worth.

An entry with two transmitters sets **Operator** to MULTI-OP and **Transmitters** to TWO in the
Cabrillo section, and each computer chooses the transmitter it logs for. Band-change limits then
count for each transmitter, the serial number counts up on each band where the rules say so, and
the number is written at the end of each Cabrillo line.

In the WAE DX Contest, **QTC…** beside the score, or Alt+Q, opens the reports that stations pass
on. To send, enter the station: the window offers up to ten contacts not reported yet, the oldest
first, and none with that station itself. In CW each line has a button that sends it, and nothing
goes out by itself. In SSB you read them out, and in RTTY you send them from your RTTY program. To
take a series, type the number of the series and one report on each line, such as `1307 DA1AA 431`.
A series is kept when you press its **Log** button. It counts in the score and in the time on the
air, is written as `QTC` lines in the Cabrillo file, and can be corrected or deleted in the same window.

To take one contact out of the entry, open it and tick **Leave out of the contest**. It stays
in the log, brings no points and no dupe, and becomes an `X-QSO` line in the Cabrillo file.

### Live scoreboard

**Live scoreboard** in the Contest dialog shows your score to everyone on
[contestonlinescore.com](https://contestonlinescore.com/) during a contest. It is off until you
press **Post this contest**, and off again for the next contest.

- You need an account there. Type its call and password. The password is kept in this
  computer's password store.
- The score goes out every five minutes while it changes, and when you press **Post now**.
- It sends your call, the operators' calls, the Cabrillo categories, club, location, country,
  zones and four-character grid, and the contacts, points and multipliers on each band. It
  sends no contact, name or address.
- The scoreboard has its own names for some contests. When it says that the contest is not
  valid, copy the Contest ID from its list of supported contests.
- When it refuses the score, or does not know your password, posting ends and the dialog says
  why. When it cannot be reached, the next try is five minutes later.
- With a shared log, turn it on at one computer. Check that the sponsor's rules allow it.

### Two radios

With [several radios](https://github.com/fathomradio/fathomradiosuite/blob/main/docs/station-api.md#several-radios)
on this computer, **Second line for** beside the contest mode gives another radio an entry
line of its own. Both lines log into this logbook. You type on one, and the other shows its
dial, call, exchange and serial number. `Alt+X`, or **Type here**, changes over. Each line
keeps its own contest mode and its place in the contact.

- Message keys and `Enter` go to the radio of the line you type on. Its name is in front of
  the list of keys. A program that sends must run at the station of that radio.
- Only one radio sends at a time. A key pressed for one radio first stops the message of the
  other. While that one says that it still sends, nothing goes out here. The stations let
  only one radio transmit in any case, unless both were started with `--tx-together`.
- A repeated CQ goes on while you type on the other line, until you send there. `Esc` stops
  the messages of both radios.
- A contact that waits keeps the serial number it was given, and the other line takes the next.
- Each radio can have [an ear of its own](#voice).
- Voice keying and talking belong to the first radio. Changing the line switches them off.
- Clicking a spot tunes the radio of the line you type on.

### Practice

**Practice…** in the Contest dialog opens a second window with the contest the dialog shows,
your messages and your call files. Made-up stations answer your CQ there, or call CQ
themselves, on the computer's usual sound output. Work them on the entry line as in the
contest. The line at the top sets the mode, the speed, how many call at once and the noise,
and says after each contact whether the call and the exchange were copied right. A call that
you finish or correct while its message is sounding goes into the message, as it does on the
air, except on phone.

- **CW:** the stations send Morse, each at a speed and pitch of its own.
- **Phone:** they speak with the voices of this computer, one after the other, and spell their
  calls as Alfa, Bravo, Charlie. Your message is spoken too. No voice service on the internet
  is used. A computer without a voice of its own shows their words instead.
- **RTTY** and **PSK:** what they send is printed letter by letter, one line for each station,
  with more wrong letters when there is more noise. RTTY is heard too, and PSK is not.

In every mode `F1` to `F8` send the text of your CW messages, and no recording is played. The
list of modes has those that the contest counts. FT8 and FT4 cannot be practised.

Nothing is sent. The practice has no connection to the station, the radio or the internet,
and its log is deleted with the window. The stations send what the contest exchanges. Their
calls are made up, and a real station may have one of them, so nothing from a practice
belongs in a log. Without a contest they send a serial number.

## Tiles and a small window

**Tiles** shows the spots as small boxes, with the entity as a flag, a name or
a prefix. **Fewer controls** folds the controls into one line, **Spots only**
hides the log and the entry line, and **Keep on top** keeps the window above
others where the desktop allows it. The message keys do nothing while the entry
line is hidden.

**Separate for each band** remembers the mode, feed and spots shown for each
band until the window closes. **Reset filters** shows everything again.

A right click on a spot, or Alt+M, offers what suits that column: its contacts
in the log, copy, watch, ignore, draft, tune or the map. With your grid and
theirs known, it can also ask the station to point the antenna. The logger
turns nothing; the station's owner decides.

**Worth a look**, above the spots, opens a short list with the reason, the source and
the age of each entry: a band where your own receivers hear several stations after half
an hour of silence, a park or summit within 100 km of you, and stations from your log
that you hear again. Each kind can be switched off. Needs of your log are marked on the
spots themselves, and **Alerts…** can announce them.

## Band map

Choose **Band map** in the spot pane to see one band drawn to scale, with the
radio's dial marked. Selecting a spot there never tunes the radio.

## Best bands

**Tools**, **Best bands…** answers which band to try for a place. Type a call, a country, a
continent such as `EU`, or a grid, which stands for 1000 km around it. It starts with the
call in the entry line.

The answer comes from your own log and the reports this app has kept, and it is not a
forecast. For each band and UTC hour it counts the days on which you worked the place, of the
days on which you made any contact there and then. The hours before and after count with it.
So a contest weekend counts as its days, and a band is not called good only because you use
it a lot. One day of one weighs less than nine of ten. Above that stand the bands on which a
station there reported hearing you within the last hour. What your own receivers heard is
told beside it.

**Only this time of the year** keeps to 45 days before and after today's date, in every year.
**Year by year** compares the same band and time of the year with earlier years. Contacts
through satellites, repeaters and the moon are left out, and so are those you made more than
500 km from the grid of your profile. A country needs the country file from Settings.

## Compare antennas

**Tools**, **Antennas…** compares two antennas by how strongly others receive you.
Give each antenna a name and press it when you change to it. The app never switches an
antenna. While one is named, its name stands beside the mode, and pressing it opens the
window for the next change.

The reports come from PSK Reporter, so turn on **Ask for both every 30 minutes** under
**Activity** or ask there. A report of your signal is kept with the antenna of its time. A
station that reported both antennas on the same band and mode within 30 minutes makes a pair.
Each station counts once, by the median of its pairs, and so one that reports often does not
decide. The table gives the median over the stations and the middle half of them, for each
band and for each continent when there are several.

With fewer than five stations, or when the middle half has both signs, it says that it
cannot tell. Keep the same power, and change back and forth: the band changes too, and a
station that hears only one of the antennas is in no pair. The app forgets which antenna is in
use when it closes or the computer sleeps for more than five minutes. The names and reports stay
in the log file for 400 days, or until **Delete the antennas…**. Exports and uploads do
not hold them.

## Offline map

Choose **Map** to see the current search results and filtered spots. The map
uses reported grids first. A spot without one, such as most CW spots, goes where
the same station said it was when you last worked it, and says "grid from your
log". Failing that, it goes to the home grid of a callsign lookup you already made,
and says so. The map never asks a service itself. Either is drawn with a dashed edge and marked `est`, since the station may be elsewhere today. Unknown locations stay in the keyboard list. Set a
profile grid for distance and bearing. The confirmation sources selected in
Awards separate worked and confirmed contacts.

While the map has the focus, the numbers beside the layers above it turn them on and off.

Select a grid or list row to review it. **Open contact** opens a saved entry.
**Draft** copies a spot to an empty line for review without tuning or saving.
Click any grid square to see who is in it, its distance and bearing, sunrise, sunset
and twilight there, and when both ends are in the greyline over the next 1 to 30 days. **Detach** keeps
that card beside the map while you look at other squares, up to six of them. Rest the
mouse on a square for a short look at the same. The card also gives the country, in the
United States, Canada and Australia the state or province, and the local date and time
there. The time follows the borders of the time zones in use today, good to a few kilometers,
and at sea it is ship's time. Other borders are coarse, and a country is not a DXCC
entity. All of it is on this computer. **Fit to spots** shows all spots that
have a place as close as they allow.

Spots of one entity that lie on each other show as one with their number. Choose the
number to see them all beside the map. A summit lies over a park and a park over other
spots. A ring marks the spot the radio is on, and an outline without color one that you
have worked already.

Above the map, choose a band, the radio's band or all of them, any mix of CW, Phone and
Digital, and how old contacts may be. The choice is kept, and holds for contacts, spots,
paths, grid cells, the list, the counts, who heard you and the award colors. An award or
**Who heard you** can still have a band of its own. An award is counted for one mode or for
all of them.

**Map options** sets what the map draws. **Overlay on map** lays these controls over the map
and lets it show through, so that you see a color as you change it. **Close** or Escape puts
them back beside it.

- **Projection**: Mercator, Mercator centered on home, or the round map from home, where
  a straight line from the middle is the beam heading.
- **Lines**: coastlines, borders of countries, of states and of time zones, meridians, tropics, grid squares with their names, and range
  rings from home, each with its color, strength and width.
- **Paths** of decoded messages: stations that call you, stations that call each other
  and stations heard here. Each is solid, dashed or dotted, and its dashes can move from
  the sender to the listener. They stand still when your system asks for less motion. A
  path needs a place at both ends, and one with an estimated end is always dotted.
- **Stations**: colored by kind (worked, confirmed, spot), by band or by mode, each with a
  color you can change. Gray means that the band or mode is not known.
- **Sky**: night from the horizon or from the end of a twilight, and where the sun and
  moon are overhead. With the moon on, a line says where it stands from home and
  whether it is low or below the horizon.
- **Grid cells**: worked and confirmed grids, and stations a decoder hears now. A grid
  with both is split. Live ones fade out after the minutes you choose. Cluster spots
  are not colored, since they do not say whom a station is calling.
- **Color by award**: DXCC entities, continents, US states, US counties, contiguous US grids or
  Canadian provinces that are needed, worked or
  confirmed, on one band or mode or on all. It counts the whole log, not only the search
  results. The map has no outline of many small islands, nor of England, Scotland and Wales
  apart, and none of counties in Alaska. They are counted, and a line says how many there are. DXCC entities that are needed
  come from the country file. Click a part for the bands it was worked on, and see **Awards** for the same
  as a list.
- **Background, on this computer**: the height of the land and the depth of the sea in nine
  styles, or the Earth from space in two, with another style while the sun is down at your grid. It is
  off until you turn it on, comes with the app, and works without internet on every projection. A point of it
  is 7 to 9 km, so close in it has no detail. The heights are from NOAA's ETOPO 2022, the picture
  from space is NASA's Blue Marble. The street map lies over it. Neither is for navigation.
- **Street map, over the internet**: roads, towns, water and borders under everything else, off
  until you turn it on. It needs one of the Mercator projections. Choose among eight styles, light and dark, another
  style while the sun is down at your grid, the brightness, and whether places are named. It
  shows main roads and not every street, since the closest view is about 80 km across.
  - Pieces come from [OpenFreeMap](https://openfreemap.org/) as you move the map, so OpenFreeMap
    can see which area you look at. Nothing else about you is sent. What was shown stays on this
    computer, up to 200 MB, and works without internet.
  - **Keep for offline use**: move the map to where you are going, zoom in, give the area a name
    and download it before you leave. One download has at most 1,000 pieces and 50 MB. A smaller
    area has closer detail. An area stays until you remove it. **Check this computer…** names
    the areas you have.
  - The data is © [OpenStreetMap contributors](https://www.openstreetmap.org/copyright), under
    the Open Database License, in the form of [OpenMapTiles](https://openmaptiles.org/).
- **From NOAA, over the internet**: all are off until you turn them on.
  - **Space weather**: solar flux, sunspots, the A index and the latest three-hour Kp below
    the map, with a warning in a storm and the forecast for storms in the next days.
  - **Aurora**: where it is likely overhead, from 10, 30 and 50 percent. **Strength** makes
    its colors fainter or stronger.
  - **US weather radar**: echoes near the ground over the contiguous United States, in three
    steps from 20, 35 and 50 dBZ. Each square of a tenth of a degree, about 10 km, shows its
    strongest echo, so it is coarser than the radar. The time and age of the picture are below the map. After
    30 minutes without a new one it is no longer drawn. No color can also mean that no radar
    reaches there. Do not use it to decide whether you are safe from a storm.
  - **Highest usable frequency**: the highest band that the F2 layer of the ionosphere sends back
    now, over a hop of 3000 km or from straight up, for contacts nearby (NVIS). For a hop, look
    at the map halfway between the stations, not at your own place. It is worked out here from
    the height and density of the layer in NOAA's GloTEC model, in squares of 5 by 2.5 degrees,
    and is about 20 minutes old when it comes. Where few stations measure, the model falls back
    on the usual state of the ionosphere. It says nothing about noise, about absorption on the
    low bands by day, or about sporadic E. After two hours without a new one it is no longer
    drawn. Each is about 2.5 MB.
  - **Picture of the sun**: the newest one from the solar telescope of the GOES satellites, at
    one of six wavelengths. The time it was taken is written in it. Click it to make it large.
    Each is up to about 1.5 MB.
- **How often you worked each part at this hour**: your own log in squares of 10 by 5 degrees,
  counted as in [Best bands](#best-bands), on the map's band or on the best one for each square.
  Hold the pointer over a square for the days on each band. A contact without a grid stands at
  the place the country file gives for its country.
- **Who heard a station**: the stations that reported hearing you, or the station of the
  selected spot, each with its signal, band, mode
  and time, or a heat map of the reports in squares of 10 by 5 degrees. Choose how far back,
  up to 24 hours, and one band or all. It uses the reports that **Activity** has fetched from
  PSK Reporter, and asks nobody itself. The heat map can take the place of the grid cells. A selected mark offers **Look up in the log**.
- A selected mark says which networks reported it and where its place comes from: a grid heard
  on the air here, one passed on by others, a park or summit, your log, or a callsign lookup.
  The last two are estimates.
- A selected spot whose CQ names a continent, `USA`, a state or a province gets the outline of
  that area: whom the CQ is for, not where the station is. A spot without a place gets the
  outline of the entity that its call stands for, where the map has it, and says so.
- **NCDXF/IARU beacons**: the 18 beacons of the International Beacon Project, off until you turn
  them on. The ones whose turn it is have their band beside them, and the others are hollow.
  A line names them. It goes by the published schedule and this computer's clock. Nothing is
  received, and a beacon may be off the air. Selecting one does not tune the radio.
- **Gift route of 24 December**: offered in December and off until you turn it on. A sleigh
  reaches each country at the midnight of the sun there, from the date line westward. A line
  below the map counts down to its start by your clock, then says the stops made and the next
  one. It is worked out on this computer.
- **Saved views**: six places on the map to return to, also with Alt+1 to Alt+6 while the map has the focus.

It is kept on this computer. **Reset map display** undoes it, except the kept views.

Check **Log reported grid** only after verifying the locator for that call.
Use **Back to log** to return to the table. Without the street map and the choices from NOAA, no download is needed. None needs an account.

With any of these on, FathomLogger asks the Space Weather Prediction Center
of NOAA every 30 minutes while the map is open, and for the radar NOAA's public store at
Amazon every 10 minutes, about 1 MB each time. Nothing about you is sent. A line says how
old the space weather is, and the last answer stays for when you are offline. An aurora
forecast more than two hours past its time is not drawn. The data is in the public domain,
and NOAA has no part in this app.

## TV or second screen

**Settings**, **Display**, **Other screens…** shows the map, the spot list or the log on a TV, a
phone, a tablet or a second monitor, in its web browser. It is off until you turn it on.

1. Choose where the screens are: on this computer, for a second monitor, or on your network.
2. Turn on **Show on other screens**, then choose **Add a screen…**.
3. Open the page it names on the screen, and type a name and the code there.
4. Choose **Accept** here.

Each screen shows the map and the spots, one of them, the log, the log with a form for new contacts, or nothing. You choose that here for
each one. Turning the switch off, or closing FathomLogger, stops every screen at once. Accepted screens
are remembered and go on when it is on again. **Remove** makes one ask for a new code.

The map follows what you chose under **Display** and its bands, modes and ages. It shows the
whole map or one of your kept views, with its background or street map, but without the award colors, the aurora, the gift route
and who heard you. The list holds the spots you see here, in the same order, as many as fit.
The map comes anew every 10 seconds. The page fits itself to the screen and stays sharp at
any size. It says so when FathomLogger no longer answers.

**Log** is for a phone or a tablet. It lists the newest contacts with date, time, band, mode,
reports and the other station's reference, and finds a call in the whole log with the same
words as the search here. It reads the log every 10 seconds and shows at most 500 contacts at
once. Names, notes, grids and your accounts are not sent. The log is off for each screen
until you choose it.

**Log, and new contacts** also lets that screen add contacts, for example from a chair in the
garden or for a second person who writes. Choose it only for someone who may write in your
log. The frequency and the mode follow the radio until you type there. The contact gets the
time at which you press **Log contact**, your station and your operator, and goes the same way as
one from the window, with its backups and uploads. A station that is already in the log is
asked about first. When no answer comes, press again: the same contact is not added twice.
Nothing waits on the screen while FathomLogger cannot be reached. Correct and delete contacts
here. During a contest nothing is added, because the exchange and the score are kept here.

**On the station's page** is for operating from away. `fathom-stationd` can serve one page to paired
devices with the radio, sending and, if you choose it here, this log. It is off until you choose
**Log** or **Log, and new contacts**, and the device needs **May use the log** on the station's
controls as well. The rules are the same as for a screen: a contact is asked about when the log has
it, is not added twice, and is not taken during a contest. FathomLogger has to be open.
See [the station API](https://github.com/fathomradio/fathomradiosuite/blob/main/docs/station-api.md#devices-on-your-network)
for how to add a device.

No request from a screen can tune, correct or delete anything. On a network the
page is encrypted, at a private address only, and this computer makes the certificate itself.
The browser warns about that once. Compare the fingerprint first. Some TVs refuse such a
page or have no browser. Connect a small computer to the TV then, or use a tablet.
There is no casting with Chromecast, AirPlay, Roku or DLNA and no video stream, by decision: TVs take H.264 video, which can need a patent license.

## Help

**Help**, or the `?` key, has this manual, without a network and with a search. It opens where you stopped reading. **Keys** lists every key and prints the list. Alt+F opens the log files, and Alt+O keeps the app off the internet at once. Going online again is a switch in Settings, because contacts that wait are sent then. **This app** shows the version and where the log is.

**Create report** there writes how the app is set and what went wrong, for someone who helps you. It leaves out calls, names, grids, addresses, files, accounts and the exact number of contacts. You see all of it first and can add what happened. **Remove personal details** takes the same things out of your own words. The app sends it nowhere: save it or copy it yourself. It works by patterns, so read it before you give it away.

**App log**, below it, shows what the app met since it started: when the station, the radio or the cluster came and went, how many contacts a service refused, and what the window said. **Copy** leaves out calls, grids, addresses and files, and **Open data folder** opens the folder with the logbook. The file is `log/fathomlogger.log` there, 1 MB at most, with three older ones. It is not the log of your contacts and stays on this computer. Start the app with `FATHOM_LOG=debug` to write more, and to the console as well.

## Several logbooks at once

`fathomlogger-desktop --instance contest` opens a second logger beside the first, with
its own logbook, settings and window. The name has 1 to 24 letters, digits, spaces, `-`
or `_`. Starting the same name again, or the usual logger again, brings the one that runs
to the front. Passwords for LoTW, QRZ and the others are shared, since the system keeps
them by callsign. Two loggers cannot listen on the same port. For other screens and
a shared log, the second is offered the next free port. For other logging programs,
give it a port of its own.

## A picture of the window

**Ctrl+Shift+S** copies a picture of the window and asks where to save it. Nothing else on
the screen is in it, but your callsign and the contacts shown are. It works on Linux;
Windows and macOS follow.

## New versions

**Check for updates once a day**, in **Settings**, **System**, is off at first. With it on, the app
asks fathomradio.com for the list of versions and says when a newer one is out. **Download**
gets it and checks its signature, and **Install and restart** closes the app and opens the
new version. It is refused while voice keying is on. This works for the Debian
package and the AppImage, and is built but untried for the RPM package, Windows and macOS.
Other copies open the page of the version. Older versions are listed for going back by hand.

No version is published yet and the app has no public key, so for now it installs nothing.
[New versions and installing them](https://github.com/fathomradio/fathomradiosuite/blob/main/docs/updates.md)
says what is missing.

## Before you go offline

**Settings**, **System**, **Stay offline** pauses everything that asks another computer on
the internet: sending to and fetching from the logging services, callsign lookup, the DX
cluster, park and WWFF spots, PSK Reporter, list downloads, phone alerts, the live scoreboard, new versions, space
weather and new pieces of the street map. The header says **Offline** as long as it is on, and the choice is kept for the next start.
What was on stays chosen and goes on when you switch back, except the DX cluster, which
you connect again. Contacts wait in the log meanwhile and are sent once. Phone alerts older
than ten minutes are dropped. The log, map, awards, station, radio, and a log
shared on your own network work as before.

**Check this computer…** lists what is here for a day without a
network: your station call, grid and operator, the backup, the clock, the radio, the
shared log, the park, summit and call lists with their age, the country file, the areas of the street map and
contacts that still wait for a service. What you would miss comes first. At a park the
park list counts as missing, at a summit the summit list does.

It only looks. It fetches nothing, changes nothing and sends nothing. The clock can
only be compared when the station has a GPS receiver or an offset you entered.

**Recovery stick**, on the same page, is for the day this computer breaks. **Create recovery copy…**
writes a new folder to the USB stick you choose, with the whole log as ADIF, your station,
the country file, the lists kept offline and, from the folder you name under
**Installers…**, the Fathom programs. Every file gets a checksum and is read back before
the folder counts as made. Do it again before each trip: an earlier folder stays as it is.

- **Verify recovery copy…** reads every file again. It names what is missing or damaged, and says how
  many contacts of this log are not on the stick.
- **Restore from USB…** is for the spare computer. It adds the contacts that are not there yet,
  the station when there is none, and lists that are missing or newer. Damaged files are
  left out and named.

The stick is not encrypted, so keep it as safe as the log. Passwords and keys are not on
it. Contacts read in are not sent to the logging services by themselves. If the first
computer never sent them, press **Queue earlier contacts** beside each service.

In **Settings**, **Station**, **Earlier grid squares** lists the last 50 grids your profile had, since when
in UTC, and which came from GPS. It stays on this computer.

A station started with `--gps DEVICE --gps-grid` also says which grid square it is in.
When that is not the one in your profile, FathomLogger asks: **Use FN32ab** puts it in
the profile, so that new contacts are logged from there, and **Keep** leaves it. When
your callsign and grid are kept on the [Station page](https://github.com/fathomradio/fathomradiosuite), the profile offers them with one button, too. Your
profile never changes by itself, and the square is sent to nobody until you use it.
Then it goes with your contacts like any grid in the profile.

## Awards and scorecard

**Awards** counts worked and confirmed entities, states, zones, grids, islands
and parks. **Needed** lists them one by one with each band, along with ITU
zones, continents, Canadian provinces, US counties and prefixes. **Scorecard**
compares bands and modes and shows the farthest and nearest contact on each.
Choose a distance to open its contact. Distances need both grids in the
contact.

Open **Counting every contact** in Awards to count only those made with one station
call, from one grid or since a UTC time. It also decides which spots are needed.
What is left out is listed with the reason. The log itself does not change.

## DX clusters and the Reverse Beacon Network

In the desktop window, open **Settings**, **Spots**, enter a trusted cluster's
`host:port` and your callsign, and choose **Connect**. The connection sends
your callsign in plain text. Use a callsign-only server that accepts a queued
login and line-oriented `DX de` reports. Passwords and Telnet option negotiation
are unsupported. Disconnect in Settings. The app never reconnects automatically.

Up to six connections can be open at once, and their spots share one list. A station that
several of them report is one row that names every source. Your own spots go to one cluster,
the first unless you choose **Send my spots here** on another.

For the Reverse Beacon Network, choose **Reverse Beacon Network or another skimmer feed** and
enter the address its site gives. Nothing but your call is ever sent there. Skimmers report
many stations a second, so the list keeps the newest 200 that only they report, and heard
stations does not store them. Rules, filters and alerts can treat **RBN** as a feed of its own.

A row that several sources report shows how long ago each last did. A source leaves the row
when the minutes that the rules give its feed are over.

The column **Reports** says how sure a spot is and how many stations report it:

| Word | Meaning |
|---|---|
| doubtful | a call one character away on the same frequency, within 10 minutes, has more support |
| single | one station reports it |
| likely | two do |
| sure | three or more do |

Your own receiver counts as two stations, and a call from your log as one more. A doubtful
call shows **maybe** and the better one, and the right-click menu can draft that instead. A
call in your log is never called doubtful, and digital modes are left out, since many
stations share a frequency there. **Rules** can hide what has too little support.

A CW or phone station that is reported on a new frequency, and no longer on the old one,
shows **was** with the old frequency. Its old row shows **now** with the new one.

Filter reports by band and mode, or clear the list. To report a station, enter
its call and frequency on the entry line and choose **Post spot…**. Review the
destination, call and frequency, optionally add a public comment, then choose
**Send public spot**. Your log comment stays private. After you
log a station in a park that is in your imported list, **Post a spot for…** opens
the same review with the park filled in, for 10 minutes. A successful write does
not confirm publication. The logger never retries a post.

With no cluster connected, the same review offers **Keep until connected** for 5 to 30
minutes. The spot is then listed under the entry line with the minutes it has left.
Connect a cluster and press **Send now**. Nothing is sent by itself, and a spot whose
time is over is dropped, because a cluster would show it as new. Spots that wait are
kept through a restart, on this computer only.

## Local FathomCW spots

Start FathomCW with its default loopback logger feed. From this checkout run
`cargo run -p fathomlogger-cli -- telnet K1AMXT`, replacing the example with your
callsign. This client supports the passwordless FathomCW feed on 127.0.0.1 port
7300 only. Leave authentication enabled on any shared feed.

A spot shows the station, frequency in Hz, CW mode, UTC time and copy count.
Clicks on calls in CW print draft details. The client never keys or tunes a
radio and never modifies a saved log. Stop with Ctrl+C. Restart to reconnect.
Recent spots can replay at login. The feed supplies time to the nearest minute,
so the client fills seconds with zero and infers the nearest UTC date.

For a disposable check run `cargo run -p fathomlogger-cli -- telnet K1AMXT --practice`
and click a call in CW. The first valid click writes and verifies one contact
in memory, then exits and discards the log. Practice times out after 60 seconds
of inactivity. Use the local_cluster example from FathomCW to try this without
a receiver.

## Layout

```
crates/fathomlogger-core     QSOs, stations, contest entry, the logbook thread
crates/fathomlogger-adif     ADIF 3.1.x, Cabrillo and EDI
crates/fathomlogger-db       SQLite WAL, FTS5, parks, summits, sync rows
crates/fathomlogger-awards   DXCC, WAS, VUCC, WAZ, IOTA, POTA
crates/fathomlogger-spots    de-duplication, needed entities, QSY
crates/fathomlogger-sync     offline queue, retry, conflicts
crates/fathomlogger-live     club log exchange over a private network
crates/fathomlogger-screens  the map and the spots on other screens
crates/fathomlogger-ipc      suite bus and the WSJT-X UDP codec
crates/fathomlogger-cli      profile, parks, summits, import, search, export, check-adif, cabrillo, from-cabrillo, validate
docs/                        architecture, roadmap, shared UI contract
```

The crate graph is in [docs/architecture.md](docs/architecture.md).

## Building

On Linux the desktop window also needs ALSA's development files (`libasound2-dev` on
Debian and Ubuntu), for the voice panel.

Stable Rust, as [rust-toolchain.toml](../../rust-toolchain.toml) says. A C compiler is required because SQLite is built with the crate. No system SQLite package is required.

Run `../../scripts/check.sh fathomlogger rust` to check the logbook engine.

Run `cargo run -p fathomlogger-cli -- station` to check station availability. The logger can work standalone when the station daemon is unavailable.

The desktop window is in `src-tauri/`, with the React tree in `web/`. With Node 24, run `npm run dev` for the browser preview, which saves nothing, or `cd src-tauri && cargo tauri dev` for the window (install the Tauri CLI with `cargo install tauri-cli --locked`, and run `npm run build` once before). It stores the log at the path `cargo run -p fathomlogger-cli -- path` prints, or at `FATHOMLOGGER_DB`. Follow the [web and Rust checklist](CONTRIBUTING.md#local-verification) before opening a pull request.

### Linux packages

```bash
npm ci
cd src-tauri && npx @tauri-apps/cli@2 build --bundles deb,rpm
```

This writes a `.deb` and an `.rpm` for the computer it runs on to `../../target/release/bundle/`. Build on the oldest system that should be able to use them. They are not signed. Installing one, for example with `sudo apt install ./Fathom\ Logger_0.1.0_amd64.deb`, adds the app to the menu. It starts nothing and opens no port.

Whoever gets a package must be able to get its source. Commit, then run `../../scripts/source.sh OUT_DIR` and put the archive that it writes beside the packages. It holds this repository, the shared code and every Rust library, 70 MB or so. A release published on GitHub gets it by itself. The `licenses` folder of an installed package has the license texts.

The `.rpm` needs OpenSSL 3, which Fedora 45 and openSUSE Tumbleweed install with it. Packages built on Ubuntu 24.04 open their window on both. Arch Linux has no package: with `webkit2gtk-4.1`, `alsa-lib`, `openssl-3` and `gst-plugins-base` installed, the program from the `.deb` runs there.

Release builds use thin LTO and one codegen unit, matching FathomCW. Tests are optimized at `opt-level = 2`.

```bash
cargo run -p fathomlogger-cli -- version
cargo run -p fathomlogger-cli -- path
cargo run -p fathomlogger-cli -- validate --call N0CALL --date 20261217 --time 194400 --band 20M --mode CW --freq 14.025
cargo run -p fathomlogger-cli -- profile log.sqlite --call N0CALL --grid FN31 --park K-0001
cargo run -p fathomlogger-cli -- parks import log.sqlite parks.csv
cargo run -p fathomlogger-cli -- import log.sqlite log.adi
cargo run -p fathomlogger-cli -- search log.sqlite N0CALL
cargo run -p fathomlogger-cli -- export log.sqlite backup.adi
cargo run -p fathomlogger-cli -- check-adif log.adi
cargo run -p fathomlogger-cli -- cabrillo log.adi --call N0CALL --contest TEST --operator SINGLE-OP --band ALL --power LOW
cargo run -p fathomlogger-cli -- from-cabrillo contest.log --digital FT8 > contest.adi
```

`cargo deny check` enforces the license list in [deny.toml](../../deny.toml) when cargo-deny is installed. The list is MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, Unicode-DFS-2016, BSL-1.0, MPL-2.0, LGPL-2.1-or-later and GPL-2.0-or-later.

## License

The source is under the GNU General Public License, version 2 or later: [LICENSE](../../LICENSE). Built programs contain Apache-2.0 libraries and are distributed under version 3 or later. [NOTICE.md](../../NOTICE.md) has the copyright notice and the parts under other licenses.
