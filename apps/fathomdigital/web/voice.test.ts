import assert from "node:assert/strict"
import { test } from "node:test"

import type { Heard } from "./api.ts"
import { DEFAULTS, modeChange, orderOf, parseSettings, readingOf, readyFor, speechOrder, whyNotSend, whyNotTalk } from "./settings.ts"
import { decibels, hearVoice, NO_VOICE, voiceText, type Voice } from "./voice.ts"

const now = (started_ms: number, snr_db: number): Heard => ({ type: "voice", snr_db, off_hz: 3, seconds: 1, started_ms })
const over = (started_ms: number, seconds: number, finished = true): Heard => ({ type: "voice_over", started_ms, seconds, finished })
const all = (news: Heard[], v: Voice = NO_VOICE) => news.reduce((v, h) => hearVoice(v, h, false), v)

test("an over is kept with its best reading, the newest first", () => {
  const v = all([now(1000, 4), now(1000, 9), now(1000, 6), over(1000, 5), now(9000, -1), over(9000, 2, false)])
  assert.deepEqual(v.overs.map((o) => [o.startedMs, o.snrDb, o.finished]), [[9000, -1, false], [1000, 9, true]])
  assert.equal(v.now, null)
  assert.equal(all([now(1, 0), over(1, 0)]).overs.length, 0)
  let many = NO_VOICE
  for (let n = 1; n < 80; n++) many = all([now(n, 1), over(n, 1)], many)
  assert.equal(many.overs.length, 50)
})

test("the state says what to do", () => {
  assert.equal(voiceText(NO_VOICE, false), "Not listening")
  assert.equal(voiceText(all([now(1, 1)]), true), "Receiving speech")
  assert.match(voiceText(all([{ type: "voice_off", way: 1 }]), true), /too high/)
  assert.match(voiceText(all([{ type: "voice_off", way: -1 }]), true), /too low/)
  const gone = all([now(1, 1), { type: "speaker", name: "Headphones", why: null }, { type: "away", why: "gone" }])
  assert.deepEqual([gone.now, gone.speaker], [null, null])
  assert.equal(decibels(-2.4), "−2 dB")
})

test("speech is played only where the operator chose, and sent only from a microphone that they chose", () => {
  assert.equal(DEFAULTS.speaker, null)
  const s = { ...DEFAULTS, ...modeChange("freedv"), output: { kind: "default" as const }, speaker: "Headphones" }
  assert.deepEqual(readingOf(s), { kind: "voice", speaker: "Headphones", radio: { kind: "default" } })
  assert.match(whyNotSend(s, "TEST")!, /Press Talk/)
  assert.ok("not" in readyFor(s, 0, false), "no other app can open the microphone")
  assert.match(whyNotTalk(s)!, /microphone/)
  assert.equal(speechOrder(s), null)
  const ready = { ...s, microphone: "Headset" }
  assert.deepEqual(speechOrder(ready)?.microphone, { kind: "device", name: "Headset" })
  assert.equal(speechOrder({ ...ready, output: null }), null)
  assert.equal(speechOrder({ ...ready, running: true, source: "test" }), null)
  assert.equal(parseSettings(JSON.stringify(ready)).microphone, "Headset")
  assert.equal(orderOf(s, "TEST"), null)
  assert.equal(parseSettings(JSON.stringify(s)).speaker, "Headphones")
  assert.equal(parseSettings(`{"speaker":7}`).speaker, null)
})
