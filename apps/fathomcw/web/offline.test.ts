import assert from "node:assert/strict"
import { test } from "node:test"

import { pausedPsk, readOffline, setOffline } from "./src/offline.ts"

test("PSK Reporter says that it is paused only when it was chosen", () => {
  assert.match(pausedPsk(true, true) ?? "", /^Paused/)
  assert.equal(pausedPsk(true, false), null)
  assert.equal(pausedPsk(false, true), null)
})

test("a page without the desktop app has no switch", async () => {
  assert.equal(await readOffline(), false)
  await setOffline(true)
  const asked: [string, unknown][] = []
  const shell = { core: { invoke: async (command: string, args?: object) => { asked.push([command, args]); return true } } }
  Object.assign(globalThis, { __TAURI__: shell })
  try {
    assert.equal(await readOffline(), true)
    await setOffline(false)
  } finally {
    Reflect.deleteProperty(globalThis, "__TAURI__")
  }
  assert.deepEqual(asked, [["net_offline", undefined], ["net_set_offline", { off: false }]])
})
