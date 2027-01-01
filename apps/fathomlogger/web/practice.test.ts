import assert from "node:assert/strict"
import test from "node:test"

import type { ContestSetup } from "./api.ts"
import { PracticeSound } from "./practice-sound.ts"
import { garbled, letterMs, PracticeScreen, practiceModes, spoken, teleprinted } from "./practice-modes.ts"
import { begun, exchangeOf, keying, lasts, madeUp, PracticeBand, practiceLine, PRACTICE_START, sameExchange, type Heard, type PracticeWay } from "./practice.ts"

/** Dice that fall the same way each time. */
function dice(seed: number) {
  let x = seed
  return () => {
    x = (x * 1103515245 + 12345) % 2147483648
    return x / 2147483648
  }
}
const setup = (parts: { kind: string; letters?: string; also?: string[]; list?: string[]; or?: { kind: string }[]; optional?: boolean }[], more = {}) =>
  ({ id: "TEST", points: 1, multiplier: "none", since: null, definition: { report: true, modes: [], parts: parts.map((p) => ({ letters: "", also: [], ...p })), ...more } }) as unknown as ContestSetup

function band(way: PracticeWay, contest: ContestSetup | null = null, seed = 3, mode = "CW", sounding = () => false) {
  const heard: Heard[] = []
  const phases: string[] = []
  const b = new PracticeBand({ myCall: "N0CALL", contest, dice: dice(seed), sounding, settings: { ...PRACTICE_START, way, mode, callers: 1 }, hear: (s) => heard.push(...s), told: (id, phase) => phases.push(`${id} ${phase}`) })
  let now = 0
  /** Let time pass in steps, and give what stations said. */
  const wait = (ms: number) => {
    const from = heard.length
    for (const end = now + ms; now < end; ) b.tick((now += 100))
    return heard.slice(from).filter((h) => h.from !== "me")
  }
  const send = (text: string) => {
    const id = b.send(text, 30, now)
    return { id, answer: wait(lasts(mode, text, mode === "CW" ? 30 : PRACTICE_START.talk) + 200) }
  }
  b.begin(way, now)
  return { b, heard, phases, wait, send }
}

test("keying follows the usual lengths", () => {
  // PARIS and the pause after it are 50 dits.
  const { ms } = keying("PARIS PARIS", 20)
  assert.equal(Math.round(ms / 60), 93)
  assert.deepEqual(keying("E", 12), { down: [[0, 100]], ms: 100 })
  assert.equal(keying("", 20).ms, 0)
})

test("a call that is corrected goes into the message on the air", () => {
  assert.equal(begun("K1AB 5NN", 30, 0), 1)
  assert.equal(begun("K1AB 5NN", 30, 1e6), 8)
  // Between the call and the report nothing new has begun.
  const call = keying("K1AB", 30).ms
  assert.equal(begun("K1AB 5NN", 30, call + 40), 4)
  const { b, heard, phases, wait } = band("run")
  const id = b.send("K1AB 5NN 05", 30, 0)
  wait(call - 100)
  assert.equal(b.change("another", "K1ABC 5NN 05", call - 100), false)
  assert.ok(b.change(id, "K1ABC 5NN 05", call - 100))
  const on = heard.at(-1)!
  assert.deepEqual([on.from, on.text, on.inMs], ["me", "K1ABC 5NN 05", 100 - call])
  wait(keying("K1ABC 5NN 05", 30).ms - call)
  assert.equal(phases.at(-1), `${id} sending`)
  wait(400)
  assert.equal(phases.at(-1), `${id} sent`)
  assert.equal(b.change(id, "K1ABD", 1e6), false, "it is over")
})

test("a letter that went out cannot be changed", () => {
  const said: unknown[] = []
  const b = new PracticeBand({ myCall: "N0CALL", contest: null, dice: dice(3), hear: () => {}, told: (...all) => said.push(all) })
  const id = b.send("K1AB 5NN", 30, 0)
  b.change(id, "W1AB 5NN", 100)
  assert.deepEqual(said.at(-1), [id, "sending", "that part has been sent", "K1AB 5NN"])
})

test("a run goes from the CQ to a contact that is checked", () => {
  const { b, phases, send, wait } = band("run", setup([{ kind: "zone" }]))
  let calls: Heard[] = []
  for (let n = 0; n < 5 && !calls.length; n++) calls = send("CQ TEST N0CALL N0CALL TEST").answer
  const call = calls[0]!.text.split(" ")[0]!
  assert.deepEqual(phases.slice(0, 2), ["practice-1 sending", "practice-1 sent"])
  // A part of the call brings the call again, and so does a wrong one.
  assert.ok(send(`${call.slice(0, 3)}?`).answer[0]!.text.includes(call))
  assert.ok(send(`${call.slice(0, -1)}${call.endsWith("Q") ? "X" : "Q"} 5NN 05`).answer[0]!.text.includes(call))
  const said = send(`${call} 5NN 05`).answer[0]!.text
  assert.match(said, /^5NN [\dTN]{2}$/)
  assert.equal(send("AGN").answer.length, 1)
  const zone = said.split(" ")[1]!.replaceAll("T", "0").replaceAll("N", "9")
  assert.equal(b.logged({ call, exchangeRcvd: String(Number(zone)) })!.right, true)
  send("TU N0CALL")
  assert.ok(!b.calls.includes(call), "it is done and gone")
  wait(60_000)
  assert.deepEqual(b.calls, [], "nobody calls for ever")
})

test("a wrong call or exchange is told", () => {
  const { b, send } = band("run", setup([{ kind: "zone" }]))
  while (!b.calls.length) send("CQ N0CALL")
  const call = b.calls[0]!
  send(`${call} 5NN 05`)
  const wrong = b.logged({ call, exchangeRcvd: "41" })!
  assert.equal(wrong.wrong, "exchange")
  assert.match(practiceLine(b.marked), /^1 logged, 0 right\. The last sent \d\d, not 41$/)
  assert.equal(practiceLine([]), "0 logged, 0 right")
})

test("one that calls CQ is answered, and the next one comes", () => {
  const { b, send, wait } = band("search", setup([{ kind: "serial" }]))
  const cq = wait(1000)[0]!.text
  const call = b.calls[0]!
  assert.equal(cq, `CQ TEST ${call} ${call} TEST`)
  assert.match(send("N0CALL").answer[0]!.text, /^N0CALL 5NN /)
  assert.ok(send("NR?").answer[0]!.text.startsWith("5NN"))
  b.logged({ call, exchangeRcvd: "1" })
  assert.equal(send("5NN 001").answer[0]!.text, `TU ${call} TEST`)
  wait(12_000)
  assert.notEqual(b.calls[0], call)
})

test("nothing is answered while the operator still sends, and a stop is told", () => {
  const { b, phases, heard } = band("run")
  const id = b.send("CQ N0CALL", 20, 0)
  b.tick(1000)
  assert.equal(heard.length, 1)
  assert.equal(b.stop(), true)
  assert.deepEqual(phases, [`${id} sending`, `${id} stopped`])
  b.tick(60_000)
  assert.equal(heard.length, 1)
  assert.equal(b.stop(), false)
})

test("stations send what the contest exchanges", () => {
  const roll = dice(9)
  for (let n = 0; n < 200; n++) {
    const home = madeUp(roll)
    assert.match(home.call, /^[A-Z]{1,2}\d[A-Z]{2,3}$/)
    assert.match(exchangeOf(home, setup([{ kind: "class", letters: "ABCDEF" }, { kind: "section", also: ["DX"] }]), roll), /^[1-8][A-F] [A-Z]{2,3}$/)
    assert.match(exchangeOf(home, setup([{ kind: "serial" }, { kind: "precedence", letters: "AB" }, { kind: "check" }, { kind: "section" }]), roll), /^\d{3,4} [AB] \d\d (?!DX)[A-Z]{2,3}$/)
    const canada = { kind: "list" as const, list: ["provinces"], or: [{ kind: "serial" as const }] }
    assert.match(exchangeOf(home, setup([canada]), roll), /^\d{3,4}$/)
    assert.match(exchangeOf(home, null, roll), /^\d{3,4}$/)
    const place = { kind: "list", list: ["states48"], or: [{ kind: "power" }] }
    assert.match(exchangeOf(home, setup([place]), roll), home.place === "DX" ? /^(100|KW|5)$/ : /^[A-Z]{2}$/)
    assert.match(exchangeOf(home, setup([{ kind: "zone" }, { ...place, optional: true }]), roll), home.place === "DX" ? /^\d\d$/ : /^\d\d [A-Z]{2}$/)
    assert.match(exchangeOf(home, setup([{ kind: "grid" }, { kind: "itu" }]), roll), /^[A-R]{2}\d\d \d+$/)
  }
})

test("a number is the same however it is written", () => {
  for (const typed of ["5", "05", "TT5", "005"]) assert.ok(sameExchange("005", typed), typed)
  assert.ok(sameExchange("3A EMA", " 3a  ema "))
  for (const typed of ["", "6", "5 5", "E"]) assert.ok(!sameExchange("005", typed), typed)
  assert.ok(!sameExchange("TN", "09"), "Tennessee is no number")
})

test("a contest is practised in the modes that it counts", () => {
  const modes = (more: object) => practiceModes(setup([], more).definition)
  assert.deepEqual(practiceModes(null), ["CW", "SSB", "RTTY"])
  assert.deepEqual(modes({ modes: ["PH"] }), ["SSB"])
  assert.deepEqual(modes({ modes: ["FM"] }), ["FM"])
  assert.deepEqual(modes({ modes: ["DG"] }), ["PSK31"])
  assert.deepEqual(modes({ modes: ["DG"], threeModes: true }), ["RTTY"])
  assert.deepEqual(modes({ modes: ["DG"], onlyModes: ["PSK63", "BPSK63"] }), ["PSK63"])
  assert.deepEqual(modes({ modes: ["CW", "PH", "RY"], notModes: ["RTTY"] }), ["CW", "SSB"])
  assert.deepEqual(modes({ modes: ["DG"], onlyModes: ["FT8", "FT4"] }), [], "those programs have their own windows")
})

test("a run works the same on phone and in RTTY", () => {
  for (const [mode, sent] of [["SSB", /^59 \d\d$/], ["RTTY", /^599 \d\d$/]] as const) {
    const { b, send } = band("run", setup([{ kind: "zone" }]), 3, mode)
    let calls: Heard[] = []
    for (let n = 0; n < 5 && !calls.length; n++) calls = send("CQ TEST N0CALL").answer
    const call = calls[0]!.text.split(" ")[0]!
    assert.equal(calls[0]!.mode, mode)
    const said = send(`${call} 59 05`).answer[0]!.text
    assert.match(said, sent, "no cut numbers")
    assert.equal(b.logged({ call, exchangeRcvd: said.split(" ")[1]! })!.right, true)
  }
})

test("another mode brings other stations", () => {
  const { b, phases, send } = band("run")
  while (!b.calls.length) send("CQ N0CALL")
  b.send("TU", 30, 0)
  b.turnTo("SSB", 0)
  assert.match(phases.at(-1)!, /stopped$/)
  assert.deepEqual([b.calls, b.settings.mode], [[], "SSB"])
})

test("a voice that is still speaking is waited for, but not for ever", () => {
  let speaking = true
  const { b, phases, wait } = band("run", null, 3, "SSB", () => speaking)
  const id = b.send("TU", null, 0)
  wait(lasts("SSB", "TU", PRACTICE_START.talk) + 1000)
  assert.equal(phases.at(-1), `${id} sending`)
  speaking = false
  wait(100)
  assert.equal(phases.at(-1), `${id} sent`)
  speaking = true
  const other = b.send("TU", null, 3000)
  wait(20_000)
  assert.equal(phases.at(-1), `${other} sent`)
})

test("a message on the air can be changed in RTTY, and not on phone", () => {
  for (const [mode, taken] of [["RTTY", "K1ABC 599"], ["SSB", "K1AB 599"]] as const) {
    const { b, heard } = band("run", null, 3, mode)
    const told: unknown[] = []
    Object.assign(b, { told: (...all: unknown[]) => told.push(all.at(-1)) })
    const id = b.send("K1AB 599", null, 0)
    b.change(id, "K1ABC 599", 300)
    assert.equal(told.at(-1), taken)
    assert.equal(heard.length, mode === "RTTY" ? 2 : 1)
  }
})

test("a message is spoken as operators say it", () => {
  assert.equal(spoken("K1AB/P 59 05"), "Kilo one Alfa Bravo stroke Papa, five nine, zero five")
  assert.equal(spoken("CQ TEST"), "C Q, contest")
  assert.equal(spoken("WA 814 JIM", ["JIM"]), "Whiskey Alfa, eight one four, Jim")
  assert.equal(spoken("TU K1A"), "thank you, Kilo one Alfa")
  assert.equal(spoken("K1A?"), "Kilo one Alfa again")
})

test("RTTY has the codes of the teleprinter alphabet", () => {
  // Letters shift, R Y, figures shift, 5 9, letters shift, E.
  assert.deepEqual(teleprinted("RY59E"), [31, 10, 21, 27, 16, 24, 31, 1])
  assert.deepEqual(teleprinted("A 1"), [31, 3, 4, 27, 23])
  assert.deepEqual(teleprinted("QA0?/"), [31, 23, 3, 27, 22, 25, 29])
  // RY takes three codes of 165 ms.
  assert.equal(Math.round(letterMs("RTTY", "RY") * 2), 495)
})

test("what is received prints letter by letter, and stops when the operator sends", () => {
  const screen = new PracticeScreen()
  screen.add({ mine: false, text: "K1AMXR", letterMs: 100, inMs: 200 }, 0)
  assert.deepEqual(screen.lines(100), [])
  assert.deepEqual(screen.lines(450), [{ mine: false, text: "K1A" }])
  screen.add({ mine: true, text: "K1AB", letterMs: 100, inMs: 0 }, 450)
  screen.add({ mine: true, text: "K1AMXR", letterMs: 100, inMs: -200 }, 650)
  assert.deepEqual(screen.lines(5000), [{ mine: false, text: "K1A" }, { mine: true, text: "K1AMXR" }])
  assert.equal(garbled("K1 AB", 0, () => 0), "K1 AB")
  assert.match(garbled("K1 AB", 1, () => 0.5), /^\w\w \w\w$/)
})

test("only voices of this computer speak, and the operator cuts them short", async () => {
  const said: { text: string; voice: { name: string } }[] = []
  let cancelled = 0
  const voices = [{ name: "Far", lang: "en-US", localService: false, default: true }, { name: "Own", lang: "en-US", localService: true, default: false }, { name: "Eigen", lang: "de-DE", localService: true, default: false }]
  Object.assign(globalThis, {
    speechSynthesis: { getVoices: () => voices, speak: (u: (typeof said)[number]) => said.push(u), cancel: () => cancelled++, speaking: false, pending: false },
    SpeechSynthesisUtterance: class { text: string; constructor(text: string) { this.text = text } },
  })
  try {
    const sound = new PracticeSound()
    Object.assign(sound, { context: { currentTime: 0 } })
    sound.tune("SSB")
    assert.equal(sound.heard("SSB"), true)
    const station = { from: "K1AMXR", text: "K1A", mode: "SSB", speed: 1, offsetHz: 0, level: 0.5, inMs: 0 }
    sound.play([station])
    assert.equal(sound.speaking(), true, "about to speak")
    await new Promise((wake) => setTimeout(wake, 10))
    assert.deepEqual(said.map((u) => [u.text, u.voice.name]), [["Kilo one Alfa", "Own"]])
    sound.play([{ ...station, inMs: 5 }, { ...station, from: "me", text: "TU" }])
    await new Promise((wake) => setTimeout(wake, 20))
    assert.deepEqual([said.length, said[1]!.text, cancelled], [2, "thank you", 1])
    voices.splice(1)
    assert.equal(sound.heard("SSB"), false, "a voice on the internet is none")
  } finally {
    Object.assign(globalThis, { speechSynthesis: undefined, SpeechSynthesisUtterance: undefined })
  }
})
