import assert from "node:assert/strict"
import { test } from "node:test"
import { explain, parseConverters, parseStored, shiftFor } from "./converter.ts"
import { parseSettings } from "./settings.ts"

test("a converter applies to its own range only", () => {
  const text = "2400-2450: 2256, 10489 to 10490:10057.0003"
  assert.equal(shiftFor(text, [2_401_000_000, 2_401_000_000]), 2_256_000_000)
  assert.equal(shiftFor(text, [10_489_550_000, 10_489_800_000]), 10_057_000_300)
  assert.equal(shiftFor(text, [145_800_000, 145_800_000]), 0)
  // Half of a passband would need the radio on two bands.
  assert.equal(shiftFor(text, [2_449_000_000, 2_451_000_000]), 0)
  assert.equal(shiftFor(text, null), 0)
  // An upconverter puts shortwave higher.
  assert.equal(shiftFor("1-30: -125", [29_400_000, 29_500_000]), -125_000_000)
})

test("what makes no sense is not used", () => {
  for (const bad of ["2400", "2450-2400: 2256", "2400-2450: 2400", "2400-2450: 2600", "2400-2450: 0", "2400-2450 2256", "x"]) {
    assert.equal(parseConverters(bad), null, bad)
    assert.equal(shiftFor(bad, [2_401_000_000, 2_401_000_000]), 0)
  }
  assert.deepEqual(parseConverters(""), [])
  assert.match(explain("x", "received"), /such as/)
  assert.equal(explain("2400-2450: 2256", "received"), "2400 to 2450 MHz is received with the radio on 144 to 194 MHz.")
})

test("they are kept with the settings", () => {
  const settings = parseSettings(JSON.stringify({ converters: { receive: "2400-2450: 2256", transmit: 5 } }))
  assert.deepEqual(settings.converters, { receive: "2400-2450: 2256", transmit: "" })
  assert.deepEqual(parseStored(null), { receive: "", transmit: "" })
})
