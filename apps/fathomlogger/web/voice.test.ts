import { readSenderCards, saveSenderCards } from "./voice.ts"
import assert from "node:assert/strict"
import { test } from "node:test"

import { USUAL_SPEECH } from "./speech.ts"
import { ALERT_KINDS, hushAlerts, muteSounds, packed, playAlert, playOn, playLogged, speakAlert } from "./alerts.ts"
import { clipLine, clipsOf, heardIn, levelWords, meter, operatorKey, recordingFor, secondsSince, senderWords, tapeWords, type Clip } from "./voice.ts"

const clip: Clip = { id: "1", atMs: Date.UTC(2026, 11, 23, 14, 12), seconds: 24.2, freqHz: 14_250_000, mode: "SSB", call: "K1ABC", contact: 7, keep: false, text: "" }

test("a level is judged in words", () => {
  const l = (peakDb: number, clipped = 0) => levelWords({ peakDb, meanDb: peakDb - 12, clipped })
  assert.ok(l(-12).ok)
  assert.match(l(-12, 3).text, /cut off/)
  assert.match(l(-55).text, /quiet/)
  assert.match(l(-1).text, /Close/)
  assert.equal(l(-120).text, "Silent")
  assert.deepEqual([meter(-120), meter(-30), meter(3)], [0, 0.5, 1])
})

test("a recording belongs to its contact only near its day", () => {
  assert.equal(clipsOf([clip], { id: 7, date: "2026-12-23" }).length, 1)
  assert.equal(clipsOf([clip], { id: 7, date: "2025-01-02" }).length, 0, "another log's number 7")
  assert.equal(clipsOf([clip], { id: 8, date: "2026-12-23" }).length, 0)
  assert.equal(clipLine(clip), "2026-12-23 1412 · K1ABC · 14.25 SSB · 24 s")
  assert.equal(operatorKey("k1abc/p"), "K1ABC-P")
})

test("a contact keeps its own length, within what is remembered", () => {
  assert.equal(secondsSince(undefined, 0, 5), 60)
  assert.equal(secondsSince(0, 45_000, 5), 60)
  assert.equal(secondsSince(0, 900_000, 5), 300)
})

test("calls, a report and numbers are found in what was written down", () => {
  assert.deepEqual(heardIn("CQ contest, kilo one alfa bravo charlie, kilo one alpha bravo Charlie."), { calls: ["K1ABC"], report: null, numbers: [] })
  assert.deepEqual(heardIn("Kilo One Alfa Bravo Charlie Kilo One Alfa Bravo Charlie").calls, ["K1ABC"])
  assert.deepEqual(heardIn("November zero Charlie Alfa Lima Lima portable, you are five nine zero five").calls, ["N0CALL/P"])
  assert.deepEqual(heardIn("you are five nine zero five"), { calls: [], report: "59", numbers: ["05"] })
  assert.deepEqual(heardIn("K1ABC 59 number 123, thanks"), { calls: ["K1ABC"], report: "59", numbers: ["123"] })
  assert.deepEqual(heardIn("I have a nice day in India"), { calls: [], report: null, numbers: [] })
  assert.deepEqual(heardIn("Whiskey 1 Alfa Mike X-ray Yankee").calls, ["W1AMXY"])
})

test("a phone key asks for the operator's own recording, and else for the plain name", () => {
  const own = [{ name: "cq", seconds: 3 }]
  assert.equal(recordingFor("cq", "k1abc/p", own), "K1ABC-P/cq")
  assert.equal(recordingFor("tu", "K1ABC", own), "tu")
})

test("the voice sender says what is on the air first", () => {
  const s = { sending: "", vox: "off" as const, microphone: true, problem: "", byHand: false, takesHand: true, takesParts: true }
  assert.equal(senderWords(s), null)
  assert.match(senderWords({ ...s, vox: "armed" })!, /keying is on/)
  assert.match(senderWords({ ...s, vox: "armed", byHand: true })!, /Hold it to talk/)
  assert.match(senderWords({ ...s, vox: "open" })!, /on the air/)
  assert.equal(senderWords({ ...s, vox: "armed", sending: "K1ABC/cq" }), "Sending K1ABC/cq")
})

test("muting holds back every sound until it is taken off", async () => {
  assert.equal(await playLogged(1), false)
  muteSounds(true)
  assert.deepEqual([speakAlert("K1ABC", USUAL_SPEECH), await playLogged(1), await playAlert(ALERT_KINDS[0][0], 1, undefined, { getItem: () => null })], [true, true, true])
  // The end of voice keying does not end it.
  hushAlerts(true)
  hushAlerts(false)
  assert.equal(await playLogged(1), true)
  muteSounds(false)
  assert.equal(await playLogged(1), false)
})

test("no alert makes a sound while voice keying is armed", async () => {
  // Without a sound system both answer false, so true means they were held back.
  assert.equal(speakAlert("K1ABC", USUAL_SPEECH), false)
  hushAlerts(true)
  assert.equal(speakAlert("K1ABC", USUAL_SPEECH), true)
  assert.equal(await playAlert(ALERT_KINDS[0][0], 1, undefined, { getItem: () => null }), true)
  hushAlerts(false)
  assert.equal(speakAlert("K1ABC", USUAL_SPEECH), false)
})

test("a chosen output is told to be quiet, and gets 16 bit samples", () => {
  const told: boolean[] = []
  const to = { play: async () => {}, quiet: async (on: boolean) => void told.push(on) }
  muteSounds(true)
  playOn(to)
  hushAlerts(true)
  hushAlerts(false)
  muteSounds(false)
  playOn(null)
  muteSounds(true)
  muteSounds(false)
  assert.deepEqual(told, [true, true, true, false])
  assert.deepEqual([...atob(packed(Float32Array.of(0, 1, -2, 0.5)))].map((c) => c.charCodeAt(0)), [0, 0, 255, 127, 1, 128, 0, 64])
  assert.equal(atob(packed(new Float32Array(50_000))).length, 100_000)
})

test("the contest recording says that it runs, waits or broke off", () => {
  const tape = { running: true, seconds: 3_720, breaks: 0, folder: "" }
  assert.equal(tapeWords({ tapeSince: null, tape }), null)
  assert.deepEqual(tapeWords({ tapeSince: 1, tape }), { text: "Recording the contest, 1:02", ok: true })
  assert.match(tapeWords({ tapeSince: 1, tape: { ...tape, running: false, breaks: 2 } })!.text, /waits for sound.*broke off 2 times/)
})

test("the voice sender's cards are kept, and nothing else", () => {
  const data = new Map<string, string>()
  const store = { getItem: (k: string) => data.get(k) ?? null, setItem: (k: string, v: string) => void data.set(k, v) }
  assert.deepEqual(readSenderCards(store), { output: "", monitor: "" })
  saveSenderCards(store, { output: "USB Audio CODEC", monitor: "Headset" })
  assert.deepEqual(readSenderCards(store), { output: "USB Audio CODEC", monitor: "Headset" })
})
