import assert from "node:assert/strict"
import { test } from "node:test"

import { HEIGHTS, HOW_MANY, keysOf, readTone, soundName, TUNES, VOICES, waves } from "./sounds.ts"

test("every sound in the library is its own, short and within hearing", () => {
  const seen = new Set<string>()
  for (const tune of keysOf(TUNES)) for (const voice of keysOf(VOICES)) for (const height of keysOf(HEIGHTS)) {
    const sound = waves({ tune, voice, height })
    seen.add(JSON.stringify(sound))
    assert.ok(sound.length > 0)
    assert.ok(Math.max(...sound.map((w) => w.to)) < 3)
    for (const w of sound) {
      assert.ok(w.hz >= 200 && w.hz <= 12_000 && w.to - w.from >= 0.05)
      // Bells ring into each other and must not add up past full scale.
      const together = sound.filter((o) => o.from <= w.from && o.to > w.from).reduce((sum, o) => sum + o.level * (o.rings ? (o.to - w.from) / (o.to - o.from) : 1), 0)
      assert.ok(together <= 1, `${tune} ${voice} ${together}`)
    }
  }
  assert.equal(seen.size, HOW_MANY)
  assert.ok(HOW_MANY > 200)
})

test("Morse has the right marks, and only a known sound is read back", () => {
  assert.equal(waves({ tune: "cq", voice: "plain", height: "low" }).length, 8)
  assert.equal(soundName({ tune: "dx", voice: "bell", height: "high" }), "DX in Morse, bell, high")
  assert.deepEqual(readTone({ tune: "dx", voice: "bell", height: "high", more: 1 }), { tune: "dx", voice: "bell", height: "high" })
  for (const bad of [null, "dx", {}, { tune: "toString", voice: "bell", height: "high" }]) assert.equal(readTone(bad), null)
})
