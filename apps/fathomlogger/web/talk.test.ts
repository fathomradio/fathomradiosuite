import assert from "node:assert/strict"
import { test } from "node:test"

import { talker, talkKeyProblem } from "./talk.ts"

const wait = (ms: number) => new Promise((done) => setTimeout(done, ms))

test("a held key is told again and letting go is told last and at once", async () => {
  const told: boolean[] = []
  const talk = talker(async (on) => void told.push(on), () => assert.fail())
  talk.hold()
  talk.hold()
  await wait(620)
  assert.deepEqual(told, [true, true, true])
  talk.release()
  await wait(5)
  assert.deepEqual(told, [true, true, true, false])
  await wait(300)
  assert.equal(told.length, 4)
})

test("letting go never overtakes a press that is still on its way", async () => {
  const told: boolean[] = []
  const talk = talker(async (on) => {
    await wait(on ? 40 : 0)
    told.push(on)
  }, () => assert.fail())
  talk.hold()
  await wait(5)
  talk.release()
  assert.deepEqual(told, [])
  // Pressed again at once.
  talk.hold()
  talk.release()
  await wait(80)
  assert.deepEqual(told, [true, false])
})

test("a refused press does not try again by itself", async () => {
  const told: boolean[] = []
  let why = ""
  const talk = talker(async (on) => {
    told.push(on)
    if (on) throw Error("no station")
  }, (e) => (why = String(e)))
  talk.hold()
  await wait(320)
  assert.deepEqual(told, [true, false])
  assert.match(why, /no station/)
})

test("a key with another use cannot be the talk key", () => {
  assert.equal(talkKeyProblem({ code: "F13", key: "F13" }), null)
  assert.equal(talkKeyProblem({ code: "Pause", key: "Pause" }), null)
  assert.match(talkKeyProblem({ code: "KeyB", key: "b" }) ?? "", /types a character/)
  assert.match(talkKeyProblem({ code: "F3", key: "F3" }) ?? "", /messages/)
  assert.match(talkKeyProblem({ code: "Escape", key: "Escape" }) ?? "", /another use/)
})
