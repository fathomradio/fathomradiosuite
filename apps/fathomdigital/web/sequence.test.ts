import assert from "node:assert/strict"
import test from "node:test"

import { MOST_CQS, MOST_TRIES, nextExchange, readMessage, Sequence, type Move, type Say } from "./sequence.ts"

const MS = 15_000
const T0 = Date.parse("2027-01-02T00:00:00Z")
const text = (move: Move | null) => (move?.kind === "say" ? move.say.text : move?.kind ?? null)

/** A station on the air: our message goes out in period `n`, and `heard` is read in the one after. */
function over(run: Sequence, n: number, heard: string[], early = false): Move | null {
  run.waiting(T0 + n * MS + 500, 0)
  assert.equal(run.sent(true, T0 + n * MS + 13_000), null)
  return run.period(T0 + (n + 1) * MS, heard.map((m) => ({ text: m, snr_db: -7 })), early, T0 + (n + 2) * MS)
}
const say = (to: string, words: string): Say => ({ to, text: words, turn: "even" })

test("messages between two stations are read, and nothing else", () => {
  assert.deepEqual(readMessage("K1ABC K1ABD R-07"), { to: "K1ABC", from: "K1ABD", rest: ["R-07"] })
  assert.deepEqual(readMessage("TU; K1ABC K1ABD 579 0012")?.rest, ["579", "0012"])
  assert.deepEqual(readMessage("K1ABE RR73; K1ABC <K1ABD> -08"), { to: "K1ABC", from: "K1ABD", rest: ["-08"] })
  assert.deepEqual(readMessage("<K1ABC> <K1ABD> 570007 FN31PR")?.to, "K1ABC")
  assert.equal(readMessage("CQ K1ABC FN31"), null)
  assert.equal(readMessage("TNX FER QSO"), null)
})

test("one press carries a contact through to its end", () => {
  const run = new Sequence("ft8", "k1abc")
  assert.equal(text(run.press(say("K1ABD", "K1ABD K1ABC FN31"))), "K1ABD K1ABC FN31")
  assert.equal(run.with, "K1ABD")
  const report = over(run, 0, ["CQ K1ABE FN42", "K1ABC K1ABD -11"], true)
  assert.deepEqual(report, { kind: "answer", text: "K1ABC K1ABD -11", snrDb: -7, turn: "even" }, "a first look is enough")
  run.say(say("K1ABD", "K1ABD K1ABC R-07"))
  assert.equal(text(over(run, 2, ["K1ABC K1ABD RR73"])), "answer")
  run.say(say("K1ABD", "K1ABD K1ABC 73"))
  assert.deepEqual(over(run, 4, []), { kind: "done", call: "K1ABD" })
  assert.equal(run.on, false)
})

test("a message without an answer goes out a few times, and then no more", () => {
  const run = new Sequence("ft8", "K1ABC")
  run.press(say("K1ABD", "K1ABD K1ABC -07"))
  for (let n = 1; n < MOST_TRIES; n += 1) assert.equal(text(over(run, 2 * n, ["CQ K1ABD FN42"])), "K1ABD K1ABC -07", `try ${n + 1}`)
  const end = over(run, 2 * MOST_TRIES, [])
  assert.ok(end?.kind === "ended" && end.goOn && end.why.includes("did not answer"))
  assert.equal(run.on, false)
})

test("it waits for the whole period before it repeats, and only for theirs", () => {
  const run = new Sequence("ft8", "K1ABC")
  run.press(say("K1ABD", "K1ABD K1ABC -07"))
  assert.equal(over(run, 2, [], true), null, "the first look may have missed it")
  assert.equal(run.period(T0 + 1 * MS, [], false, T0), null, "from before the message")
  assert.equal(run.period(T0 + 2 * MS, [], false, T0), null, "our own period")
  const move = run.period(T0 + 3 * MS, [], false, T0 + 4 * MS)
  assert.ok(move?.kind === "say" && move.say.turn === "even")
})

test("a station that works another one is left alone", () => {
  const run = new Sequence("ft8", "K1ABC")
  run.press(say("K1ABD", "K1ABD K1ABC FN31"))
  const move = over(run, 0, ["K1ABE K1ABD -11"])
  assert.ok(move?.kind === "ended" && move.why.includes("another"))
})

test("who did not hear RR73 gets it again, and silence after it is the end", () => {
  const run = new Sequence("ft8", "K1ABC")
  run.press(say("K1ABD", "K1ABD K1ABC RR73"))
  assert.equal(text(over(run, 0, ["K1ABC K1ABD R-11"])), "answer")
  run.say(say("K1ABD", "K1ABD K1ABC RR73"))
  assert.equal(text(over(run, 2, ["K1ABE K1ABD -02"])), "done")
})

test("a CQ goes on up to a limit, and stops for the operator when stations answer", () => {
  const run = new Sequence("ft8", "K1ABC")
  run.press(say("", "CQ K1ABC FN31"))
  for (let n = 1; n < MOST_CQS; n += 1) assert.equal(text(over(run, 2 * n, ["K1ABE K1ABD -02"])), "CQ K1ABC FN31")
  const end = over(run, 2 * MOST_CQS, [])
  assert.ok(end?.kind === "ended" && !end.goOn)
  assert.equal(text(run.again(say("", "CQ K1ABC FN31"))), "ended", "only a press begins a new count")

  run.press(say("", "CQ K1ABC FN31"))
  assert.deepEqual(over(run, 0, ["K1ABC K1ABD FN42", "K1ABC K1ABE FN41"]), { kind: "pick", calls: ["K1ABD", "K1ABE"] })
  assert.equal(run.on, false, "nobody is answered without a press")
})

test("a stop, a failure and a receiver that fell silent end it", () => {
  const run = new Sequence("ft8", "K1ABC")
  run.press(say("K1ABD", "K1ABD K1ABC FN31"))
  run.waiting(T0 + 500, 0)
  assert.equal(text(run.sent(false, T0)), "ended")
  run.press(say("K1ABD", "K1ABD K1ABC FN31"))
  run.waiting(T0 + 500, 0)
  run.sent(true, T0 + 13_000)
  assert.equal(run.tick(T0 + 20_000), null)
  assert.equal(text(run.tick(T0 + 70_000)), "ended")
  run.press(say("K1ABD", "K1ABD K1ABC FN31"))
  run.stop()
  assert.equal(run.period(T0 + MS, [], false, T0), null)
})

test("no contact takes messages without an end", () => {
  const run = new Sequence("ft8", "K1ABC")
  let move: Move | null = run.press(say("K1ABD", "K1ABD K1ABC -07"))
  let n = 0
  while (move?.kind !== "ended" && n < 50) {
    move = over(run, 2 * n++, ["K1ABC K1ABD FN42"])
    if (move?.kind === "answer") run.say(say("K1ABD", "K1ABD K1ABC -07"))
  }
  assert.equal(n, 12)
})

test("a serial number belongs to one station and counts up before the logger does", () => {
  assert.equal(nextExchange("K1ABD", null, "007"), "007")
  const given = { call: "K1ABD", exchange: "007", done: false }
  assert.equal(nextExchange("K1ABD", given, "008"), "007", "a repeat has the same number")
  assert.equal(nextExchange("K1ABE", given, "007"), "007", "the first contact came to nothing")
  assert.equal(nextExchange("K1ABE", { ...given, done: true }, "007"), "008", "it is not logged yet")
  assert.equal(nextExchange("K1ABE", { ...given, done: true }, "008"), "008")
  assert.equal(nextExchange("K1ABE", { ...given, exchange: "099 FN31PR", done: true }, "099 FN31PR"), "100 FN31PR")
  assert.equal(nextExchange("K1ABE", { ...given, exchange: "CT", done: true }, "CT"), "CT")
})

test("the messages of a European VHF contact lead to its end on both sides", () => {
  const said = ["CQ TEST K1ABC FN31", "K1ABC K1ABD FN42", "<K1ABD> <K1ABC> 570007 FN31PR", "<K1ABC> <K1ABD> R 570012 FN42AA", "K1ABD K1ABC RR73", "K1ABC K1ABD 73"]
  const caller = new Sequence("ft8", "K1ABC")
  caller.press(say("", said[0]!))
  assert.deepEqual(over(caller, 0, [said[1]!]), { kind: "pick", calls: ["K1ABD"] })
  caller.press(say("K1ABD", said[2]!))
  assert.equal(text(over(caller, 2, [said[3]!])), "answer")
  caller.say(say("K1ABD", said[4]!))
  assert.deepEqual(over(caller, 4, [said[5]!]), { kind: "done", call: "K1ABD" })

  const other = new Sequence("ft8", "K1ABD")
  other.press(say("K1ABC", said[1]!))
  assert.equal(text(over(other, 1, [said[2]!])), "answer")
  other.say(say("K1ABC", said[3]!))
  assert.equal(text(over(other, 3, [said[4]!])), "answer")
  other.say(say("K1ABC", said[5]!))
  assert.deepEqual(over(other, 5, ["CQ TEST K1ABC FN31"]), { kind: "done", call: "K1ABC" })
})
