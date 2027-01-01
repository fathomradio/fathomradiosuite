import assert from "node:assert/strict"
import { beforeEach, test } from "node:test"
import { sendFromPage } from "./src/page-send.ts"
import type { SendStatus } from "./src/send.ts"

type Order = { what: string; body: Record<string, unknown> }
let orders: Order[] = []
/** What the listener answers: null is no answer. */
let answer: (order: Order) => Promise<object | null> | object | null = () => ({})

globalThis.fetch = (async (path: string, init: RequestInit) => {
  const order = { what: path.replace("/api/send/", ""), body: JSON.parse(init.body as string) as Record<string, unknown> }
  orders.push(order)
  const got = await answer(order)
  if (got === null) throw new TypeError("failed")
  return new Response(JSON.stringify(got), { status: "reason" in got ? 409 : 200 })
}) as typeof fetch

const keyer = { open: true, armed: true, connected: true, station: "", sending: null, waiting: 0, lines: [] }
const usual = ({ what }: Order) => (what === "arm" ? { session: "k1" } : what === "status" ? { armedBy: null, ended: null, keyer } : {})
const speed = { charWpm: 20, overallWpm: 18 }
const names = () => orders.map((o) => o.what)

beforeEach(async () => {
  answer = usual
  await sendFromPage("send_close")
  orders = []
})

test("nothing is asked for before this page is armed", async () => {
  await assert.rejects(sendFromPage("send_text", { text: "CQ", label: "" }), /Allow transmitting/)
  await sendFromPage("send_stop")
  await sendFromPage("send_speed", speed)
  await sendFromPage("send_close")
  assert.deepEqual(orders, [])
})

test("an armed page numbers its texts, and a stop counts as newer", async () => {
  await sendFromPage("send_arm", { on: true, ...speed })
  assert.deepEqual(orders[0], { what: "arm", body: speed })
  await Promise.all([sendFromPage("send_text", { text: "A", label: "F1" }), sendFromPage("send_text", { text: "B", label: "" })])
  await sendFromPage("send_stop")
  assert.deepEqual(orders.slice(1).map((o) => o.body), [
    { session: "k1", number: 1, text: "A", label: "F1" },
    { session: "k1", number: 2, text: "B", label: "" },
    { session: "k1", number: 3 },
  ])
})

test("stop does not wait for a text on its way, and drops those behind it", async () => {
  await sendFromPage("send_arm", { on: true, ...speed })
  let arrive: (got: object) => void = () => {}
  answer = (order) => (order.what === "text" ? new Promise((done) => { arrive = done }) : usual(order))
  const texts = [sendFromPage("send_text", { text: "A", label: "" }), sendFromPage("send_text", { text: "B", label: "" })]
  await new Promise((done) => setTimeout(done, 5))
  await sendFromPage("send_stop")
  arrive({})
  await Promise.all(texts)
  assert.deepEqual(names(), ["arm", "text", "stop"])
  assert.equal(orders[2].body.number, 2)
})

test("a text without an answer is not sent again, nor those behind it", async () => {
  await sendFromPage("send_arm", { on: true, ...speed })
  answer = (order) => (order.what === "text" ? null : usual(order))
  const got = await Promise.allSettled([sendFromPage("send_text", { text: "A", label: "" }), sendFromPage("send_text", { text: "B", label: "" })])
  assert.equal(got[0].status, "rejected")
  assert.deepEqual(names(), ["arm", "text"])
})

test("a page the listener disarmed says why and stays disarmed", async () => {
  await sendFromPage("send_arm", { on: true, ...speed })
  assert.equal(((await sendFromPage("send_status")) as SendStatus).armed, true)
  answer = (order) => (order.what === "status" ? { armedBy: null, ended: "lost contact", keyer: null } : usual(order))
  const now = (await sendFromPage("send_status")) as SendStatus
  assert.deepEqual([now.armed, now.open, now.lines], [false, true, ["lost contact"]])
  await assert.rejects(sendFromPage("send_text", { text: "CQ", label: "" }), /Allow transmitting/)
  answer = (order) => (order.what === "status" ? { armedBy: "Phone", ended: null, keyer: null } : usual(order))
  const other = (await sendFromPage("send_status")) as SendStatus
  assert.deepEqual([other.open, other.station], [false, "Phone may transmit now"])
})

test("closing while arming is on its way disarms at the listener", async () => {
  let arrive: (got: object) => void = () => {}
  answer = (order) => (order.what === "arm" ? new Promise((done) => { arrive = done }) : usual(order))
  const arming = sendFromPage("send_arm", { on: true, ...speed })
  await sendFromPage("send_close")
  arrive({ session: "k2" })
  await arming
  assert.deepEqual(orders.at(-1), { what: "disarm", body: { session: "k2" } })
  await assert.rejects(sendFromPage("send_text", { text: "CQ", label: "" }), /Allow transmitting/)
})
