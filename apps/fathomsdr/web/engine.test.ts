import assert from "node:assert/strict"
import { test } from "node:test"
import { Engine, threads, type Thread } from "./engine.ts"
import type { Answer, Ask } from "./engine.worker.ts"
import type { Receiver } from "./recording.ts"

const module = {} as WebAssembly.Module
const receiver = (id: number) => ({ id, dialHz: 1e6, mode: "am" }) as Receiver

/** Threads that note what they are asked, and answer with `reply`. */
function made(count: number, reply: (ask: Ask, thread: number) => unknown = () => undefined) {
  const asked: { thread: number; ask: Ask }[] = []
  let n = 0
  const engine = new Engine(module, count, () => {
    const thread = n
    n += 1
    const t: Thread = {
      onmessage: null, onerror: null, terminate() {},
      postMessage(ask) {
        asked.push({ thread, ask })
        queueMicrotask(() => {
          let answer: Answer
          try { answer = { id: ask.id, value: reply(ask, thread) } } catch (e) { answer = { id: ask.id, error: (e as Error).message } }
          t.onmessage?.({ data: answer } as MessageEvent<Answer>)
        })
      },
    }
    return t
  })
  return { engine, asked, of: (name: string) => asked.filter(a => a.ask.name === name) }
}

test("a core is left for the page", () => {
  assert.deepEqual([1, 2, 4, 32].map(cores => threads(cores, 8)), [1, 1, 3, 8])
})

test("receivers are spread over the threads and stay where they are", async () => {
  const { engine, of } = made(3)
  for (const id of [1, 2, 3, 4]) await engine.set(receiver(id), 1e6)
  await engine.set(receiver(2), 1e6)
  assert.deepEqual(of("set").map(a => a.thread), [0, 1, 2, 0, 1])
  engine.remove(3)
  await engine.set(receiver(5), 1e6)
  assert.equal(of("set").at(-1)!.thread, 2)
})

test("a refused receiver leaves nothing behind", async () => {
  const { engine, of } = made(2, ask => {
    if (ask.name === "set" && (ask.args[0] as Receiver).id === 1) throw Error("outside the capture")
    return { events: [], receivers: [] }
  })
  await assert.rejects(engine.set(receiver(1), 1e6), /outside the capture/)
  await engine.listen(0, 10)
  assert.equal(of("listen").length, 0)
})

test("one piece holds every receiver, and what they noticed in order", async () => {
  const { engine } = made(2, (ask, thread) => ask.name !== "listen" ? undefined : {
    events: [{ id: thread + 1, sample: 100 - thread, state: "open" }],
    receivers: (ask.args[2] as number[]).map(id => ({ id, audio: new Float32Array(1), stereo: -1, station: "null" })),
  })
  for (const id of [1, 2, 3]) await engine.set(receiver(id), 1e6)
  const piece = await engine.listen(0, 1000)
  assert.deepEqual(piece.receivers.map(r => r.id).sort(), [1, 2, 3])
  assert.deepEqual(piece.events.map(e => e.sample), [99, 100])
})

test("lines are shared out once each, and stop when the view changes", async () => {
  const { engine, of } = made(3, () => new Float32Array(4))
  const jobs = Array.from({ length: 20 }, (_, line) => ({ line, from: line, to: line + 1 }))
  const got: number[] = []
  await engine.lines(jobs, 1024, -1, 1, 4, () => true, line => got.push(line))
  assert.deepEqual(got.sort((a, b) => a - b), jobs.map(j => j.line))
  assert.equal(new Set(of("line").map(a => a.thread)).size, 3)
  await engine.lines(jobs, 1024, -1, 1, 4, () => got.length < 25, line => got.push(line))
  assert.equal(got.length, 25)
})

test("a thread that breaks says so to whoever waits", async () => {
  let broken: Thread | undefined
  const engine = new Engine(module, 1, () => (broken = { onmessage: null, onerror: null, postMessage() {}, terminate() {} }))
  const waiting = engine.scanSamples()
  broken!.onerror!({ message: "out of memory" } as ErrorEvent)
  await assert.rejects(waiting, /out of memory/)
})
