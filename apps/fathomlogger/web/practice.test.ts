import assert from "node:assert/strict"
import test from "node:test"

import type { ContestSetup } from "./api.ts"
import { begun, countsMorse, exchangeOf, keying, madeUp, PracticeBand, practiceLine, PRACTICE_START, sameExchange, type Heard, type PracticeWay } from "./practice.ts"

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

function band(way: PracticeWay, contest: ContestSetup | null = null, seed = 3) {
  const heard: Heard[] = []
  const phases: string[] = []
  const b = new PracticeBand({ myCall: "N0CALL", contest, dice: dice(seed), settings: { ...PRACTICE_START, way, callers: 1 }, hear: (s) => heard.push(...s), told: (id, phase) => phases.push(`${id} ${phase}`) })
  let now = 0
  /** Let time pass in steps, and give what stations said. */
  const wait = (ms: number) => {
    const from = heard.length
    for (const end = now + ms; now < end; ) b.tick((now += 100))
    return heard.slice(from).filter((h) => h.from !== "me")
  }
  const send = (text: string) => {
    const id = b.send(text, 30, now)
    return { id, answer: wait(keying(text, 30).ms + 200) }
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
  assert.equal(countsMorse(setup([], { modes: ["PH"] }).definition), false)
  assert.equal(countsMorse(null), true)
})

test("a number is the same however it is written", () => {
  for (const typed of ["5", "05", "TT5", "005"]) assert.ok(sameExchange("005", typed), typed)
  assert.ok(sameExchange("3A EMA", " 3a  ema "))
  for (const typed of ["", "6", "5 5", "E"]) assert.ok(!sameExchange("005", typed), typed)
  assert.ok(!sameExchange("TN", "09"), "Tennessee is no number")
})
