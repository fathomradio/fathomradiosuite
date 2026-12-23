# Logging and hunting coverage

[Roadmap](roadmap.md) · [Suite checklist](https://github.com/fathomradio/fathom/issues/46) · [Related work](https://github.com/fathomradio/fathomlogger/issues/19)

Phases 1–2 cover entry and history, 3–4 awards, rosters and activation hunting, 5 delivery and lookup, and 6 station integration. SQLite stays authoritative offline. Keep the ADIF source intact and derive display state separately. A selection never saves, uploads or tunes by itself.

These are acceptance requirements. Check a row only after all listed behaviors and its applicable compatibility cases in the suite tracker pass. Record a test, supported platforms and any remaining limits in the tracking issue. A simulation alone cannot establish live service or hardware support.

## Log sources and delivery

- [ ] **L001** Discover decoder logs for each named instance, add local ADIF sources and manage individual startup, manual reload, toolbar, connection and outbound policies.
- [ ] **L002** Maintain an independent local backup of new contacts, reload after restart, merge overlapping sources and unload the view without damaging originals.
- [ ] **L003** Import 24 hours of reception history as observations and distinguish heard stations from confirmed contacts.
- [ ] **L004** Retrieve remote logbooks and connected desktop logs. Apply provider confirmation policy and report last fetch, failure and partial history.
- [ ] **L005** Support immediate and deferred logging, a visible pending queue, send-all, export to ADIF, independent destination status, credential tests and retry without duplicate delivery.
- [ ] **L006** Connect to desktop general and contest loggers on separate ports. Show status, choose startup import and confirmation source, honor custom park and summit fields and control fan-out to other logs.
- [ ] **L007** Monitor connected logger frequency, band and mode. Populate an entry from a spot, optionally request tuning through the station and avoid loops when both systems log.
- [ ] **L008** Support ADIF datagrams, version-specific desktop logger interfaces, remote-control and logging channels with distinct connection states and port settings.
- [ ] **L009** Support each documented remote upload route, signed submission with selectable certificate and location, API key and profile discovery, and service-specific errors.
- [ ] **L010** Choose authoritative location per confirmation source, last loaded or none. Rebuild derived fields without changing imported records. Progress: entity and CQ zone are worked out from the call while counting, only where the record has none, and never saved. Open: the choice of location per confirmation source.
- [x] **L011** Apply independent station callsign, operating grid and UTC start filters to log-derived views and reveal excluded records. Done: Awards takes a station call, the start of the operator's own grid and a UTC start, each by itself or together. They decide awards, needed lists, the scorecard, the marathon and which spots are needed. Contacts left out are counted and listed with the reason, and open with a click. The log, contests and duplicate checks do not change. Limit: checked on fictional contacts.
- [ ] **L012** Create drafts from the active VFO, feed, decoder, map or manual entry. Lock captured values against further radio changes and review before save.
- [ ] **L013** Validate ADIF types, permitted lengths and values. Offer QSO and own-station tabs, station defaults, propagation and other fields, park and summit context, and preserve unknown fields. Progress: a satellite contact takes its satellite and downlink on the entry line and in the contact form, the contact form takes every ADIF propagation mode and the operator's own grid, power, antenna and radio, and values it does not know are kept. Open: separate tabs, further own-station fields and permitted lengths.
- [ ] **L014** Let operators add, hide, resize, reorder and reset responsive entry tiles. Remember field widths and maintain a readable minimum size.

## Identity and lookup

- [ ] **L015** Offer multiple selectable callsign services, account tests, manual and contextual search, automatic lookup when calling and optional close after logging.
- [ ] **L016** Cache and refresh entity and prefix data, US and Canadian call data, recent confirmation participation, electronic cards and bureau request status.
- [ ] **L017** Display station name, location, license class, entity, zones, islands, timezone, county, coordinates, confirmation instructions, prior contacts and service memberships. Progress: the entry line shows entity, continent, CQ and ITU zones from the operator's country file, and earlier contacts and history. Open: name, address, license class, county, coordinates, QSL route and memberships, which need a lookup service.
- [ ] **L018** Let operators opt into log enrichment and separately authorize filling missing grids. Preserve transmitted data, provenance and uncertainty.
- [ ] **L019** Interpret portable calls and identify maritime and aeronautical mobile stations without assigning a false DXCC entity. Progress: `/MM` and `/AM` calls are marked and get no entity. Portable prefixes, suffixes and call areas follow the operator's country file, and a record with `DXCC` 0 stays in no entity. Checked on fictional calls. Open: comparison with a real log.

## Live call roster

- [ ] **L020** Combine decoded stations from selected instances. Show visible and total counts, transmitting station, directed CQ or called party, full message and the station being worked.
- [ ] **L021** Switch between detailed rows and compact tiles with entity choices. Collapse to one control line, hide controls, pin above other windows, adjust visual filters and reset them.
- [ ] **L022** Explain each match, caller, outgoing call and active conversation. Distinguish current target, transmitting, new, previously worked, confirmed, other-band, new mode and all-time-first status. Progress: the spot list tells never worked from new on this band or mode and from still unconfirmed, and names the watch a station matches. Open: digital decodes, callers and the current conversation.
- [ ] **L023** Show inferred grid, ambiguous county, activity, service participation, last upload and park or summit markers without relying on color alone.
- [ ] **L024** Select worked or confirmed hunting. Compare current band and mode, current band with all or digital modes, all bands with current, all or digital modes, or tracked awards. Progress: a hunt counts the whole log, each band, each mode group, each single mode, or a band with either, for worked or confirmed contacts. Open: tracked awards.
- [ ] **L025** Hunt calls, grids, entities, annual marathon entities and zones, prefixes, parks, summits, CQ and ITU zones, states, counties, continents and named watchers. Keep direct callers visible. Progress: entities, US states, grids, CQ and ITU zones, continents, prefixes, islands, parks, summits, and this year's marathon countries and zones can each be hunted or left out, and named watchers follow a call, reference, grid, entity, spotter or comment. A spot rarely gives a state or island. Open: counties, which a spot does not give, and direct callers.
- [ ] **L026** Combine wanted-only, CQ-only, closing messages as CQ, new calls, grid present, same or other entity and heard-me rules. Preserve new activation exceptions. Progress: the list can keep to stations that need something, call a general CQ, are not in the log or gave a grid, in any combination. Watched stations and parks and summits never worked stay. Open: closing messages, entity and heard-me rules.
- [ ] **L027** Limit by minimum signal, maximum time error, audio range, confirmation membership and upload recency, electronic card and online request availability.
- [ ] **L028** Select, reorder, recolor, sort both ways and reset columns. Freeze headers and primary call. Reveal band and mode when multiple sources require it.
- [ ] **L029** Include station and target, radio, reason, message, grid, park, summit, flag, entity, marathon, state, county, continent, zones, prefix, dB, DT, frequency, range, azimuth and service indicators.
- [ ] **L030** Track lifetime, age, last reciprocal spot strength and age, UTC and even or odd periods. Offer one-second refresh, row expiry, band-change clearing and delay while focused.
- [ ] **L031** Dispatch context actions for lookup, message preparation, clipboard, antenna aim, watch, ignore and map focus or entity flash from the relevant cell.
- [ ] **L032** Create case-insensitive exact or regex watchers for caller, target, grid or full message. Name, enable and date-limit them in UTC. Create rules directly from a cell. Progress: watches match exactly, in part or by a case-insensitive pattern, have a name, can be switched off and end on a UTC date. The selected spot makes one with a click. Open: targets and messages of decoded stations.
- [ ] **L033** Ignore individual calls, directed CQs globally or by entity, grids, entities and zones. Remove one or all rules. Preserve a station in an active exchange. Progress: calls, entities, CQ zones, grids and spotters can be ignored and restored one at a time or all together, and the station in the entry line stays. Open: directed CQs and stations in an exchange in another app.
- [ ] **L034** Track multiple sponsor awards and endorsements, pause or remove each, explain contributions on hover and distinguish progress, qualification and completion.

## Feed roster and spot routing

- [ ] **L035** Combine cluster and CW skimmer feeds across voice, CW and digital modes. Deduplicate by source and time. Filter modes and bands, clear both views and expire spots after a selectable 1–60 minutes. Progress: cluster and suite spots merge, filter by band, mode or kind of mode, clear, and stay for 1 to 60 minutes. Open: a live skimmer feed.
- [ ] **L036** Maintain independent hunting scope, exceptions, alerts, ignores, watchers, layout and columns for feeds. Include band-specific and mixed phone and CW scopes. Progress: cluster and suite spots share one set of hunting, watch and ignore rules, saved on this computer. Open: separate rules for each feed, band-specific rules and a column layout.
- [ ] **L037** Show spotter, spotted and reporting entities and continents, MHz, comment and CQ status excluding contest CQs. Offer spotter lookup, copy and watch. Progress: the list shows the spotter, the spotted entity, MHz and the comment, with the spotter's continent and zone on hover, a general CQ is marked and a contest CQ is not, and a spotter can be watched or copied. Open: lookup.
- [ ] **L038** Hide self-spots, follow active band and mode and suppress individual spotters or their regions on both list and map. Match variants of a skimmer identifier. Progress: a spotter can be ignored, with every numbered or skimmer form of its call, on the list, band map and map. A spotter's continent or CQ zone can be ignored. Spots of the operator's own call can be hidden and never alert, and the list can follow the radio's band and kind of mode. Open: a check with a live cluster and radio.
- [ ] **L039** Prefer a matching radio, then a configured logger endpoint, then the active decoder message draft. Show the selected destination, target and reason an unavailable spot cannot be worked.
- [ ] **L040** Offer manual logging for any spot, preserve activation references and allow independent sound, push and script permissions for feeds.

## Park and summit chasing

- [ ] **L041** Merge five-minute park spots, schedules, decoded activity and references in comments. Represent unknown parks explicitly and update them when resolved. Progress: park references in the comments of cluster and suite spots are read, and a spot that says POTA without a reference is marked so until a later report gives one. Open: park spots, schedules and decoded digital activity.
- [ ] **L042** Count each activator, park, band and mode once per UTC day. Separate first-ever, prior-day and worked-today status and park-to-park opportunities. Progress: a spotted park shows as never worked, worked before today, worked today, or worked today on another band or mode, by activator, mode group and UTC day. Park-to-park chances are marked. Open: a check against a real log and hunter record.
- [ ] **L043** Show park details, activation and radio match on map and both rosters. Enable call lookup, needed highlighting, individual and all-time-first alerts and routing to a draft. Progress: the list and band map show the reference, the list shows the name from the operator's own park file, Needed marks a new park, and a draft fills the reference for review. Open: the map, a second roster and alerts.
- [ ] **L044** Optionally submit a fresh known-park contact as a spot with operator-approved comment. Record success and skip unknown parks, imports and replay.
- [x] **L045** Read and preserve POTA_REF and SIG plus SIG_INFO. Include known park references in new records, search and export. Checked by tests on Linux: import, entry, edit, search and export keep both sets, and a record whose SIG names another program keeps its POTA_REF.
- [ ] **L046** Reconcile summit feeds and local decodes. Preserve a reference across partial updates, expire on QRT or missing frequency, move immediately on a new summit and keep a currently decoded activation visible. Progress: a report without the reference keeps the one already known, a new frequency or summit replaces the old row, and QRT removes it. Open: summit feeds and local digital decodes.
- [ ] **L047** Show summit ID, name, elevation, points, region and association history and daily chase status. Distinguish never worked, worked previously and worked today. Progress: summit ID, name from the operator's own file, and never worked, worked before today or worked today. Open: elevation, points, region and association history.
- [ ] **L048** Preserve station-sent locators, label summit fallbacks, populate SOTA_REF, route a summit to the correct station and persist the chase. Progress: a draft fills one summit, saved as SIG, SIG_INFO and SOTA_REF. Open: summit locators and routing between stations.
- [ ] **L049** Export chaser CSV from local date ranges converted to UTC. Resume at the previous boundary, flag duplicates and allow preview edits and exclusions without altering the log. Progress: Settings › SOTA chaser file lists contacts with summits between two local dates, or since the last file. It marks a summit already worked that UTC day, and lets each line be changed or left out while the log keeps what it has. Checked on fictional contacts. Open: an upload to the SOTA site.

## Awards, statistics and history

- [ ] **L050** Share log, map and award filters with scrolling, sortable tables and sticky search fields. Drill into activity and distinguish worked, confirmed, wanted and missing records.
- [ ] **L051** Combine partial call, grid prefix including multi-grid contacts, band, mode family, confirmation, entity, state, county, park, summit and current UTC day. Progress: the log search takes all of these together, in the window and the CLI. Entity is the one in the record. Checked on fictional contacts. Open: a contact's entity worked out from the country file, buttons for the filters, and a check with a real log.
- [ ] **L052** Compare best bands and modes, worked and confirmed totals, farthest and nearest contacts and per-band distances. Drill into a station from the scorecard. Progress: the Scorecard view in Awards has all of these, and a distance opens its contact. Checked on fictional contacts. Open: a check with a real log.
- [ ] **L053** Track five years of annual DX Marathon entities and CQ zones. Classify mixed, digital, phone, CW, image and other contacts with award-specific image credit. Progress: the Awards dialog shows this year and the four before it, for all modes, CW, phone, digital, image and contacts with no mode, by the 2026 rules. Those rules name no image class, so image contacts count in all modes only. Open: checking the score against a submitted entry.
- [ ] **L054** List DXCC confirmed band slots, flags, numbers and needed entities. Break down CQ and ITU zones, continents, US states and counties, Canadian provinces, contiguous US grids and prefixes earned by call. Progress: the Needed view in Awards lists DXCC entities, US states, CQ and ITU zones, continents and Canadian provinces as needed, worked or confirmed, with each band, and the US counties and prefixes worked. The entities come from the country file. Open: flags, counties still needed, contiguous US grids and a check with a real log.
- [ ] **L055** Keep session heard calls, entity totals, grids, bands, zones, contact status, timestamps and recent decode history with signal, time offset, frequency, mode and message. Clear separately from the log.

## Alerts and automation

- [x] **L056** Remember roster and alert profiles by band and mode. Allow different alert and highlight selections while sharing log scope, hunting and exception rules. Done: watched, never worked, otherwise needed, and park and summit spots alert separately, using the list's hunting and ignore rules. Alerts can keep to the radio's band, or its band and kind of mode. A band, a kind of mode, or both can have its own choice of alerts, sound and speech. What is highlighted in the list and band map is chosen the same way, also with alerts off. Limit: checked on fictional spots.
- [ ] **L057** Announce one, multiple and all-time-first matches separately, including parks and summits. Choose per-decode behavior and preview substitutions, media or speech. Progress: one notice covers one station or several, first-ever matches and parks and summits have their own sounds, and each sound can be played beforehand. Open: decodes, substitutions and media.
- [ ] **L058** Match direct calls, exact, partial or regex calls and four-character grids on live decodes including WSPR. Keep these rules distinct from feed alerts.
- [ ] **L059** Trigger speech, a selectable library of over 200 licensed sounds, custom media, a popup or map centering. Record last trigger and message, flag the event and clear transient notices on band changes. Progress: an alert shows a notice, plays a generated sound and can speak where the system has a voice. The last alert is kept until the window closes, and notices clear when the radio changes band. Open: a sound library, custom media and centering the map.
- [x] **L060** Repeat until deletion or exit or fire once until explicitly reset. Allow editing, removal and rearming. Progress: a station alerts once for a band and mode, or again after a set time when it is heard again, and a reset arms everything. One station can be armed again alone. Watches can be edited, switched off and removed. Checked by tests and in a browser on Linux.
- [ ] **L061** Offer two independent phone push providers with device credentials, test delivery, enablement and provider limits. Keep secrets out of diagnostics.
- [ ] **L062** When a newly wanted station appears, pass the full roster as documented JSON to an explicitly authorized local script on Windows, macOS and Linux. Provide a keyboard toggle, feed permission and failure log. Never execute received content.

## Additional operating cases

- [ ] **L063** Keep retrieved logs available offline. Allow explicit cache invalidation and fresh import. Mark queued contacts worked immediately and retry failed submissions without changing their identity.
- [ ] **L064** Provide independent compact views and resettable display filters. Apply global feed preferences separately from per-band live choices. Exclude beacon spots and distinguish contest calls from ordinary CQ. Progress: beacons can be hidden, by a `/B` call or the spotter's comment. Open: compact views, separate live choices per band and contest calls.
- [ ] **L065** Resolve ambiguous county candidates by lookup, indicate a first entity on a band or mode and explain which endorsements a new contact would advance.
- [ ] **L066** Capture a phone contact from the radio even when a different decoder is open. Keep pinned signal or picture time and frequency, editable band and submode, current-time buttons and explicit local or UTC display.
- [ ] **L067** Route contest contacts to their selected endpoint and optionally fan out to other logs. Prevent circular submissions and preserve confirmation method and activation fields during imports.

## Log follow-through

- [ ] **L068** Let a user explicitly request confirmation for an eligible unconfirmed contact via an online request service. Filter by confirmation source and clear individual search fields.
- [ ] **L069** Supply a callsign-keyed roster snapshot with wanted and matching-rule metadata to approved alert hooks, with separate enablement for each event source.

## Acceptance exercise

Replay one decoded station, two feed reports and a delayed confirmation. Log once just before UTC midnight and again after it. Check park and summit credit independently, retry an interrupted upload, inspect the original ADIF and verify that editing the chaser export leaves the log unchanged.
