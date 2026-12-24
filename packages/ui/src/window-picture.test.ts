import assert from "node:assert/strict"
import { test } from "node:test"

import { canPicture, isPictureKey, pictureName, pictureWindow } from "./window-picture.ts"

const png = new Blob(["x"], { type: "image/png" })
const at = new Date("2026-01-31T14:05:59Z")

test("a picture is copied and then saved under a name with its time", async () => {
  const names: string[] = []
  const save = (answer: boolean) => async (name: string) => (names.push(name), answer)
  const take = async () => png
  const copy = async (p: Promise<Blob>) => assert.equal(await p, png)
  assert.equal(await pictureWindow("fathomcw", { take, copy, save: save(true) }, at), "Picture copied and saved")
  assert.equal(await pictureWindow("fathomcw", { take, copy, save: save(false) }, at), "Picture copied")
  const no = async () => Promise.reject(new Error("no"))
  assert.match(await pictureWindow("fathomcw", { take, copy: no, save: save(true) }, at), /saved. It could not be copied/)
  assert.deepEqual(new Set(names), new Set(["fathomcw-2026-01-31-1405.png"]))
  await assert.rejects(pictureWindow("fathomcw", { take: no, copy, save: save(true) }, at))
  assert.equal(names.length, 3, "nothing is saved without a picture")
  assert.equal(pictureName("a", at), "a-2026-01-31-1405.png")
})

test("the key and where it works", () => {
  const key = { key: "S", ctrlKey: true, metaKey: false, shiftKey: true, altKey: false }
  assert.ok(isPictureKey(key) && isPictureKey({ ...key, ctrlKey: false, metaKey: true }))
  assert.ok(!isPictureKey({ ...key, shiftKey: false }) && !isPictureKey({ ...key, altKey: true }) && !isPictureKey({ ...key, key: "a" }))
  const window = { __TAURI_INTERNALS__: {}, navigator: { userAgent: "Mozilla/5.0 (X11; Linux x86_64)" } }
  assert.ok(canPicture(window))
  assert.ok(!canPicture({ navigator: window.navigator }), "a page in a browser")
  assert.ok(!canPicture({ ...window, navigator: { userAgent: "Mozilla/5.0 (Windows NT 10.0)" } }))
})
