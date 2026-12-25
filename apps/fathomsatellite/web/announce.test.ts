import assert from "node:assert/strict"
import { test } from "node:test"
import { aloud, DEFAULT_ANNOUNCE, events, HOLD_S, isFirstWording, parseAnnounce, pickVoice, USUAL_SPEECH, unknownWords, unsaid, voiceNames, wording, type Announce } from "./announce.ts"
import type { Pass } from "./passes.ts"

const pass = (over: Partial<Pass> = {}): Pass => ({
  satellite: 25544, name: "ISS (ZARYA)", start: 1000, upAtStart: false, startAzimuth: 222, end: 1600, upAtEnd: false,
  endAzimuth: 59, peak: 1300, peakAzimuth: 140, peakElevation: 49, peakLat: 38, peakLon: -70, footprintKm: 2200,
  sky: [], track: [], byEye: [], ...over,
})
const texts = (passes: Pass[], now: number, over: Partial<Announce> = {}) =>
  events(passes, now, { ...DEFAULT_ANNOUNCE, ...over }, false).map(e => e.text)

test("each event stays for its time and in the order it happened", () => {
  const p = [pass()]
  assert.deepEqual(texts(p, 699), [])
  assert.deepEqual(texts(p, 700), ["ISS (ZARYA) rises in 5 minutes in the south-west, peaking at 49 degrees"])
  assert.deepEqual(texts(p, 699 + HOLD_S), texts(p, 700))
  assert.deepEqual(texts(p, 700 + HOLD_S), [])
  assert.deepEqual(texts(p, 1000), ["ISS (ZARYA) is rising in the south-west"])
  assert.deepEqual(texts(p, 1600), ["ISS (ZARYA) has set"])
  // A search that starts or ends inside a pass knows no rise or set.
  assert.deepEqual(texts([pass({ upAtStart: true })], 1000), [])
  assert.deepEqual(texts([pass({ upAtEnd: true })], 1600), [])
  assert.deepEqual(texts([pass({ name: "B", start: 1010 }), pass({ name: "A" })], 1020).map(t => t[0]), ["A", "B"])
})

test("the lead, the words and silence are the operator's", () => {
  assert.deepEqual(texts([pass()], 940, { leadMin: 1 }), ["ISS (ZARYA) rises in 1 minute in the south-west, peaking at 49 degrees"])
  assert.equal(texts([pass()], 1000, { leadMin: 0 }).length, 1)
  assert.deepEqual(texts([pass()], 1000, { how: "off" }), [])
  assert.deepEqual(texts([pass()], 1000, { words: { ...DEFAULT_ANNOUNCE.words, rise: "  " } }), [])
  assert.equal(wording("{Name} {time} {azimuth} {peak} {peakdirection} {what}", pass(), "rise", 5, false), "ISS (ZARYA) 00:16 UTC 222 49 south-east {what}")
  assert.equal(wording("{time} {azimuth} {direction}", pass({ endAzimuth: 359.7 }), "set", 5, false), "00:26 UTC 0 north")
  assert.deepEqual(unknownWords("{name} {what} {}"), ["{what}", "{}"])
})

test("a time shared with a partner is announced for each partner", () => {
  const windows = [{ call: "K1ABC", start: 1100, end: 1400, partnerPeak: 30 }, { call: "N0CALL", start: 1120, end: 1240, partnerPeak: 9 }]
  const at = (now: number, over: Partial<Announce> = {}) => events([pass({ upAtStart: true })], now, { ...DEFAULT_ANNOUNCE, ...over }, false, () => windows)
  // The first is announced ahead too, unless there is no lead.
  assert.deepEqual(at(800).map(e => e.text), ["ISS (ZARYA) is shared with K1ABC in 5 minutes, for 5 min"])
  assert.deepEqual(at(800, { leadMin: 0 }), [])
  assert.deepEqual(at(1099), [])
  assert.deepEqual(at(1130).map(e => e.text), ["ISS (ZARYA) is shared with K1ABC for 5 min", "ISS (ZARYA) is shared with N0CALL for 2 min"])
  // One partner said does not silence the other.
  assert.deepEqual(unsaid(at(1130), at(1100)).map(e => e.partner), ["N0CALL"])
  assert.deepEqual(at(1100, { words: { ...DEFAULT_ANNOUNCE.words, shared: "{partner} {time}" } }).map(e => e.text), ["K1ABC 00:18 UTC"])
})

test("an event is said once, also when a new search moves the pass", () => {
  const at = (p: Pass, now: number) => events([p], now, DEFAULT_ANNOUNCE, false)
  const said = at(pass(), 1000)
  assert.equal(unsaid(at(pass(), 1001), said).length, 0)
  assert.equal(unsaid(at(pass({ start: 1004 }), 1005), said).length, 0)
  assert.equal(unsaid(at(pass({ start: 7000, end: 7600 }), 7000), said).length, 1)
  assert.equal(unsaid(at(pass({ satellite: 1 }), 1000), said).length, 1)
})

test("stored choices fall back one by one", () => {
  assert.deepEqual(parseAnnounce(undefined), DEFAULT_ANNOUNCE)
  const mine: Announce = { how: "speech", speech: { voice: "Anna", rate: 1.5, pitch: 0.8, volume: 0.3, spelling: "words" }, leadMin: 0, words: { soon: "", rise: "Up", sharedsoon: "Soon both", shared: "Both", set: "Down" } }
  assert.deepEqual(parseAnnounce(JSON.parse(JSON.stringify(mine))), mine)
  assert.deepEqual(parseAnnounce({ how: "shout", speech: { voice: 4, rate: 9, pitch: "high", volume: -1, spelling: "loud" }, leadMin: 90, words: { rise: 3, set: "x".repeat(500) } }),
    { ...DEFAULT_ANNOUNCE, words: { ...DEFAULT_ANNOUNCE.words, set: "x".repeat(200) } })
})

test("English words get an English voice of this device", () => {
  const v = (lang: string, over = {}) => ({ lang, name: lang, localService: true, default: false, ...over })
  const [af, en, us, far] = [v("af", { default: true }), v("en-GB"), v("en-US", { default: true }), v("en-US", { localService: false, default: true })]
  assert.equal(pickVoice([af, far, en], true), en)
  assert.equal(pickVoice([en, us], true), us)
  assert.equal(pickVoice([far, af, en], false), af)
  assert.equal(pickVoice([v("de"), af], true), af)
  assert.equal(pickVoice([far], true), undefined)
  const { words } = DEFAULT_ANNOUNCE
  assert.deepEqual([isFirstWording(words), isFirstWording({ ...words, rise: "" }), isFirstWording({ ...words, rise: "Auf" })], [true, true, false])
})

test("a chosen voice is used while this device has it, and never one of a service", () => {
  const v = (name: string, over = {}) => ({ name, lang: "en-US", localService: true, default: false, ...over })
  const [usual, anna, far] = [v("Usual", { default: true }), v("Anna", { lang: "de" }), v("Far", { localService: false })]
  assert.equal(pickVoice([usual, anna, far], true, "Anna"), anna)
  assert.equal(pickVoice([usual, anna, far], true, "Far"), usual)
  assert.equal(pickVoice([usual], true, "Anna"), usual)
  assert.deepEqual(voiceNames([usual, anna, far, anna]), ["Anna", "Usual"])
})

test("only a partner's call is spelled", () => {
  const found = [{ text: "TEST-1 has set" }, { text: "TEST-1 is shared with K1ABC/P", partner: "K1ABC/P" }]
  assert.equal(aloud(found, "letters"), "TEST-1 has set. TEST-1 is shared with K 1 A B C stroke P")
  assert.equal(aloud(found, "words"), "TEST-1 has set. TEST-1 is shared with Kilo 1 Alfa Bravo Charlie stroke Papa")
  assert.equal(aloud(found.slice(0, 1), USUAL_SPEECH.spelling), found[0]!.text)
})
