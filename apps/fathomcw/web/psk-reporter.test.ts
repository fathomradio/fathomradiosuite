import { test } from "node:test"
import assert from "node:assert/strict"
import { DEFAULT_PSK, describePsk, normalizeGrid, pskBlocker, readPskSettings } from "./src/psk-reporter.ts"
import { exportSettings, readBackup } from "./src/prefs.ts"

test("grid squares are checked and tidied", () => {
  assert.equal(normalizeGrid("fn31PR"), "FN31pr")
  assert.equal(normalizeGrid(" IO91 "), "IO91")
  assert.equal(normalizeGrid("ZZ42"), null)
  assert.equal(normalizeGrid("FN4"), null)
  assert.equal(normalizeGrid("FN31hz"), null)
})

test("PSK Reporter needs a real call and a grid", () => {
  assert.match(pskBlocker("", "FN31") ?? "", /callsign/)
  assert.match(pskBlocker("N0CALL", "FN31") ?? "", /callsign/)
  assert.match(pskBlocker("K1AMXT", "") ?? "", /grid/)
  assert.equal(pskBlocker("k1amxt", "fn20"), null)
})

test("off is the default, also for junk", () => {
  assert.deepEqual(readPskSettings(null), DEFAULT_PSK)
  assert.equal(DEFAULT_PSK.enabled, false)
  assert.equal(readPskSettings("nope").enabled, false)
  assert.equal(readPskSettings(JSON.stringify({ enabled: "yes" })).enabled, false)
  assert.deepEqual(readPskSettings(JSON.stringify({ enabled: true, grid: "FN31pr", antenna: "Dipole" })), {
    enabled: true,
    grid: "FN31pr",
    antenna: "Dipole",
  })
})

test("a backup never carries PSK Reporter", () => {
  const items: Record<string, string> = { "fathom.psk": JSON.stringify({ enabled: true, grid: "FN31" }), "fathom.prefs": "{}" }
  const keys = Object.keys(items)
  const storage = { length: keys.length, key: (n: number) => keys[n] ?? null, getItem: (k: string) => items[k] ?? null }
  const backup = exportSettings(storage)
  assert.equal(backup.settings["fathom.psk"], undefined)
  const restored = readBackup(JSON.stringify({ app: "fathom", version: 1, savedAt: "", settings: items }))
  assert.equal(restored["fathom.psk"], undefined)
})

test("status reads plainly", () => {
  assert.equal(describePsk(null), "Off. Nothing is sent.")
  const on = { enabled: true, call: "K1AMXT", grid: "FN20", queued: 2, reportsSent: 0, datagramsSent: 0, lastSentUnix: null, error: null }
  assert.match(describePsk(on), /K1AMXT in FN20 · 2 waiting/)
  assert.match(describePsk({ ...on, reportsSent: 5, lastSentUnix: 1000, queued: 0 }, 1000 + 180), /5 sent · last upload 3 min ago/)
  assert.match(describePsk({ ...on, error: "no route" }), /failed: no route/)
})
