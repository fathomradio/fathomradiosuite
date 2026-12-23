import assert from "node:assert/strict"
import { test } from "node:test"

import { alertFor, alertText, choiceFor, fill, firedList, keepSound, localVoice, ownSound, markFor, newAlerts, NO_ALERTS, phoneLines, readAlerts, saveAlerts, spokenText, type AlertKind, type AlertSettings, type Fired } from "./alerts.ts"
import type { RosterRow } from "./rules.ts"

const row = (over: Partial<RosterRow> = {}): RosterRow => ({
  call: "K1ABC", freqHz: 14_025_000, mhz: "14.025", band: "20M", mode: "CW", sources: ["cluster"], reporter: "N0CALL",
  comment: "", heardMs: 1, dupe: false, needs: [], activations: [], watched: [], ...over,
})
const ALL: AlertKind[] = ["watched", "ever", "needed", "activations"]
const on = (over: Partial<AlertSettings> = {}): AlertSettings => ({ ...NO_ALERTS, on: true, kinds: ALL, ...over })
const park = (status: "today" | "before") => [{ program: "POTA" as const, reference: "US-9998", name: null, status }]

test("the most important reason wins, and a kind that is off is skipped", () => {
  const kind = (over: Partial<RosterRow>, kinds = ALL) => alertFor(row(over), kinds)?.kind
  assert.equal(kind({}), undefined)
  assert.equal(kind({ needs: ["new grid"], watched: ["Friend"] }), "ever")
  assert.equal(kind({ needs: ["new grid"], watched: ["Friend"] }, ["watched"]), "watched")
  assert.equal(kind({ needs: ["new grid on 20M"] }), "needed")
  assert.equal(kind({ needs: ["new grid on 20M"] }, ["ever"]), undefined)
  assert.equal(kind({ needs: ["unconfirmed grid"] }), "needed")
  assert.equal(kind({ activations: park("before") }), "activations")
  assert.equal(kind({ activations: park("today") }), undefined)
  assert.equal(kind({ needs: ["new grid"], dupe: true }), undefined)
})

test("a station alerts once for a band and mode until it is reset", () => {
  const fired: Fired = new Map()
  const heard = (over: Partial<RosterRow>, now: number, settings = on()) => newAlerts([row({ watched: ["Friend"], ...over })], settings, fired, now).length
  assert.equal(heard({}, 1000, NO_ALERTS), 0)
  assert.equal(heard({}, 1000), 1)
  assert.equal(heard({ freqHz: 14_026_000, heardMs: 2000 }, 2000), 0)
  assert.equal(heard({ band: "40M" }, 2000), 1)
  assert.equal(heard({ needs: ["new park"], heardMs: 3000 }, 3000), 1, "it matters more now")
  assert.equal(heard({ heardMs: 4000 }, 4000), 0)
  fired.clear()
  assert.equal(heard({}, 5000), 1)
})

test("a repeat waits its time and needs a fresh report", () => {
  const fired: Fired = new Map()
  const settings = on({ again: 10 })
  const heard = (heardMs: number, now: number) => newAlerts([row({ watched: ["Friend"], heardMs })], settings, fired, now).length
  assert.equal(heard(0, 0), 1)
  assert.equal(heard(500_000, 599_999), 0)
  assert.equal(heard(0, 600_000), 0, "not heard since")
  assert.equal(heard(500_000, 600_000), 1)
})

test("spots already listed stay quiet when alerts are turned on", () => {
  const rows = [row({ watched: ["Friend"] })]
  const fired: Fired = new Map()
  // The window drops what this first pass finds.
  newAlerts(rows, on(), fired, 0)
  const later = [...rows, row({ call: "K1AMXT", needs: ["new grid"] })]
  assert.deepEqual(newAlerts(later, on(), fired, 1).map((a) => a.call), ["K1AMXT"])
})

test("a sound from the library is kept by kind, and anything else is dropped", () => {
  const kept = new Map<string, string>()
  const store = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => void kept.set(k, v) }
  const bell = { tune: "cq", voice: "bell", height: "low" } as const
  saveAlerts(store, on({ tones: { watched: bell }, center: true }))
  assert.deepEqual([readAlerts(store).tones, readAlerts(store).center], [{ watched: bell }, true])
  store.setItem("fathomlogger.spots.alerts", JSON.stringify({ tones: { watched: "x", other: bell } }))
  assert.deepEqual(readAlerts(store).tones, {})
})

test("one notice covers one station or several", () => {
  const alerts = (n: number) => Array.from({ length: n }, () => alertFor(row({ watched: ["Friend"] }), ALL)!)
  assert.equal(alertText(alerts(1)), "K1ABC 14.025 CW: watched: Friend")
  assert.equal(alertText(alerts(2)), "2 stations: K1ABC 14.025 CW, K1ABC 14.025 CW")
  assert.match(alertText(alerts(7)), /^7 stations: .* and more$/)
  assert.equal(spokenText([{ ...alerts(1)[0], call: "VE3/N0CALL", why: "new entity" }]), "V E 3 stroke N 0 C A L L, 20 meters, new entity")
  assert.match(spokenText(alerts(2)), /^2 stations\. K 1 A B C/)
})

test("only a voice on this computer speaks", () => {
  const online = { name: "Online", localService: false, default: true }
  const first = { name: "First", localService: true, default: false }
  const usual = { name: "Usual", localService: true, default: true }
  assert.equal(localVoice([online]), undefined)
  assert.equal(localVoice([online, first]), first)
  assert.equal(localVoice([first, usual]), usual)
})

test("settings survive a restart and are off unless saved on", () => {
  let saved: string | null = null
  const store = { getItem: () => saved, setItem: (_: string, value: string) => { saved = value } }
  assert.deepEqual(readAlerts(store), NO_ALERTS)
  const chosen = on({ again: 15, speak: true, volume: 0.2, sound: false, kinds: ["needed"] })
  saveAlerts(store, chosen)
  assert.deepEqual(readAlerts(store), chosen)
  saved = '{"on":"yes","volume":9,"again":-1,"kinds":["x","ever"]}'
  assert.deepEqual(readAlerts(store), { ...NO_ALERTS, kinds: ["ever"] })
  saved = "{"
  assert.deepEqual(readAlerts(store), NO_ALERTS)
})

test("alerts can keep to the radio's band and kind of mode", () => {
  const rows = [row({ watched: ["A"] }), row({ call: "K1ABD", mode: "SSB", watched: ["A"] }), row({ call: "N0CALL", band: "40M", watched: ["A"] }), row({ call: "W1AMXT", mode: "", watched: ["A"] })]
  const heard = (where: AlertSettings["where"], dial: { band: string; mode: string } | null) =>
    newAlerts(rows, on({ where }), new Map(), 1000, dial).map((a) => a.call)
  const dial = { band: "20M", mode: "Phone" }
  assert.equal(heard("all", dial).length, 4)
  assert.deepEqual(heard("band", dial), ["K1ABC", "K1ABD", "W1AMXT"])
  // A spot that does not say its mode may be the one.
  assert.deepEqual(heard("bandMode", dial), ["K1ABD", "W1AMXT"])
  assert.equal(heard("bandMode", null).length, 4)
  assert.deepEqual(newAlerts([row({ watched: ["A"], mine: true })], on(), new Map(), 1000), [])
})

test("a band and mode can have their own choice", () => {
  const profile = (band: string, group: "" | "CW" | "Phone" | "Digital", kinds: AlertKind[]) => ({ band, group, kinds, marks: [], sound: false, speak: false })
  const settings = on({ profiles: [profile("", "Phone", ["watched"]), profile("20M", "", []), profile("20M", "CW", ["needed"])] })
  const kinds = (band: string | null, mode: string) => choiceFor(settings, band, mode).kinds
  assert.deepEqual(kinds("40M", "CW"), ALL)
  assert.deepEqual(kinds("40M", "SSB"), ["watched"])
  assert.deepEqual(kinds("20M", "SSB"), [], "a band beats a kind of mode")
  assert.deepEqual(kinds("20M", "CW"), ["needed"])
  assert.deepEqual(kinds(null, ""), ALL)
  const rows = [row({ watched: ["A"] }), row({ band: "40M", watched: ["A"] }), row({ call: "K1ABD", needs: ["new grid on 20M"] })]
  assert.deepEqual(newAlerts(rows, settings, new Map(), 1000).map((a) => `${a.call} ${a.band}`), ["K1ABC 40M", "K1ABD 20M"])
})

test("one station can be armed again without the others", () => {
  const fired: Fired = new Map()
  const rows = [row({ watched: ["A"] }), row({ band: "40M", watched: ["A"] })]
  assert.equal(newAlerts(rows, on(), fired, 1000).length, 2)
  newAlerts([row({ call: "K1ABD", watched: ["A"] })], on(), fired, 2000)
  assert.deepEqual(firedList(fired).map((f) => f.key), ["K1ABD 20M CW", "K1ABC 20M CW", "K1ABC 40M CW"])
  fired.delete("K1ABC 40M CW")
  assert.deepEqual(newAlerts(rows, on(), fired, 3000).map((a) => a.band), ["40M"])
})

test("saved profiles are checked, and one place has one", () => {
  const profile = { band: "20M", group: "CW", kinds: ["watched"], marks: ["ever"], sound: true, speak: false }
  const saved = JSON.stringify({ profiles: [profile, { ...profile, kinds: [] }, { band: "", group: "" }, { band: "9M" }, null, { group: "Digital", kinds: ["x"] }] })
  assert.deepEqual(readAlerts({ getItem: () => saved }).profiles, [profile, { band: "", group: "Digital", kinds: [], marks: [], sound: true, speak: false }])
})

test("a highlight has its own choice for each band and mode, also with alerts off", () => {
  const settings = on({ on: false, marks: ["ever"], profiles: [{ band: "20M", group: "CW", kinds: [], marks: ["watched"], sound: true, speak: false }] })
  assert.equal(markFor(row({ watched: ["A"], needs: ["new grid"] }), settings), "watched: A")
  assert.equal(markFor(row({ needs: ["new grid"] }), settings), null)
  assert.equal(markFor(row({ band: "40M", needs: ["new grid"] }), settings), "new grid")
  assert.equal(markFor(row({ band: "40M", needs: ["marathon country"] }), settings), null, "a marathon point is needed, not new")
  assert.deepEqual(newAlerts([row({ watched: ["A"] })], settings, new Map(), 1000), [])
})

test("the operator's own words take in what the alert says", () => {
  const spot = row({ watched: ["Friend"], entity: "Canada", activations: park("before"), comment: "tnx  $& {call}" })
  const [alert] = newAlerts([spot], on({ kinds: ["watched"] }), new Map(), 1000)
  assert.equal(fill("{call} {reference} in {entity}, {mhz} {mode}", alert), "K1ABC US-9998 in Canada, 14.025 CW")
  assert.equal(fill("{nothing} {constructor} {comment}", alert), "{nothing} {constructor} tnx $& {call}", "what a spot says is never filled in again")
  assert.equal(alertText([alert], "{call} up"), "K1ABC up")
  assert.equal(alertText([alert], "  "), alertText([alert]))
  assert.match(alertText([alert, alert], "{call} up"), /^2 stations/)
  assert.equal(spokenText([alert], "{call} on {band}"), "K 1 A B C on 20 meters")
})

test("own words and sounds survive a restart, and a damaged sound is left out", () => {
  const kept = new Map<string, string>()
  const store = { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => { kept.set(k, v) }, removeItem: (k: string) => { kept.delete(k) } }
  saveAlerts(store, on({ words: "{call}" }))
  assert.equal(readAlerts(store).words, "{call}")
  assert.equal(ownSound(store, "ever"), null)
  keepSound(store, "ever", { name: "bell.wav", data: "AAAA" })
  assert.deepEqual(ownSound(store, "ever"), { name: "bell.wav", data: "AAAA" })
  assert.equal(ownSound(store, "watched"), null)
  keepSound(store, "ever", null)
  assert.equal(ownSound(store, "ever"), null)
  for (const key of ["ever"]) kept.set(`fathomlogger.spots.sound.${key}`, "{")
  assert.equal(ownSound(store, "ever"), null)
})

test("a feed can have alerts of its own", () => {
  const choice = { kinds: [] as AlertKind[], marks: [], sound: true, speak: false }
  const settings = on({ profiles: [{ band: "", group: "", feed: "cluster", ...choice }, { band: "20M", group: "", ...choice, kinds: ["watched"] }] })
  const kinds = (band: string, sources: string[]) => choiceFor(settings, band, "CW", sources).kinds
  assert.deepEqual([kinds("40M", ["cluster"]), kinds("40M", ["suite"]), kinds("20M", ["cluster"])], [[], ALL, ["watched"]])
  assert.deepEqual(readAlerts({ getItem: () => JSON.stringify(settings) }).profiles, settings.profiles)
})

test("a phone gets a line for each station and the feeds it came from", () => {
  const due = newAlerts([row({ needs: ["new grid"] }), row({ call: "K1ABD", sources: ["suite", "cluster"], watched: ["K1ABD"] })], on(), new Map(), 1)
  assert.deepEqual(phoneLines(due), [
    { text: "K1ABC 14.025 CW: new grid", cluster: true, suite: false, parks: false },
    { text: "K1ABD 14.025 CW: watched: K1ABD", cluster: true, suite: true, parks: false },
  ])
  assert.equal(phoneLines(due, "{call} on {band}")[0].text, "K1ABC on 20M")
})
