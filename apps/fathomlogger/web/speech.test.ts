import assert from "node:assert/strict"
import { test } from "node:test"

import { gridsSpelled, localVoice, outputsChanged, readSpeech, spelled, USUAL_SPEECH, voiceNames } from "./speech.ts"

test("calls and grids are spelled in letters or words", () => {
  assert.equal(spelled("VE3/N0CALL", "letters"), "V E 3 stroke N 0 C A L L")
  assert.equal(spelled("n0call/p", "words"), "November 0 Charlie Alfa Lima Lima stroke Papa")
  assert.equal(spelled("XZ", "words"), "X-ray Zulu")
  assert.equal(gridsSpelled("CQ from FN31 and fn31pr, up 2", "words"), "CQ from Foxtrot November 3 1 and Foxtrot November 3 1 Papa Romeo, up 2")
  assert.equal(gridsSpelled("US-9999 599", "words"), "US-9999 599")
})

test("a chosen voice speaks while this computer has it, and never one online", () => {
  const voices = [{ name: "Online", localService: false, default: true }, { name: "Bee", localService: true, default: false }, { name: "Ant", localService: true, default: true }, { name: "Bee", localService: true, default: false }]
  assert.equal(localVoice(voices, "Bee")?.name, "Bee")
  assert.equal(localVoice(voices, "Gone")?.name, "Ant")
  assert.equal(localVoice(voices, "Online")?.name, "Ant")
  assert.equal(localVoice(voices.slice(0, 2))?.name, "Bee", "without a usual one, the first")
  assert.equal(localVoice(voices.slice(0, 1)), undefined)
  assert.deepEqual(voiceNames(voices), ["Ant", "Bee"])
})

test("saved speech keeps to what a voice can do", () => {
  assert.deepEqual(readSpeech(undefined, 0.2), { ...USUAL_SPEECH, volume: 0.2 })
  const own = { voice: "Bee", rate: 1.4, pitch: 0.8, volume: 0, spelling: "words" as const }
  assert.deepEqual(readSpeech(own, 0.5), own)
  assert.deepEqual(readSpeech({ rate: 9, pitch: "1", volume: -1, spelling: "x", voice: 4 }, 0.5), USUAL_SPEECH)
})

test("outputs that come and go are told", () => {
  assert.equal(outputsChanged(["Speakers"], ["Speakers"]), null)
  assert.equal(outputsChanged(["B", "A"], ["A", "B"]), null)
  assert.match(outputsChanged(["Speakers"], ["Speakers", "USB codec"])!, /^USB codec came\. Alerts play on/)
  assert.match(outputsChanged(["Speakers", "Headset"], ["USB codec"])!, /^USB codec came and Speakers, Headset went\./)
  assert.match(outputsChanged(["A"], [], "Desk")!, /^A went\. Alert sounds play on Desk\. Speech plays on/)
  assert.match(outputsChanged([""], ["", ""])!, /^A sound output came\./)
  assert.match(outputsChanged(["", "", ""], [""])!, /^2 sound outputs went\./)
})
