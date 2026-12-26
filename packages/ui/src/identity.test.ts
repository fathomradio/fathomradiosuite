import assert from "node:assert/strict"
import test from "node:test"

import { identityOffer } from "./identity.ts"

const kept = { call: "N0CALL", grid: "FN31pr", height_m: 120 }

test("only what the app uses and has otherwise is taken", () => {
  assert.deepEqual(identityOffer(kept, { call: "", grid: "fn31PR" }), { text: "N0CALL, FN31pr", take: { call: "N0CALL" } })
  assert.deepEqual(identityOffer(kept, { grid: "FN31", height_m: 0 }), { text: "FN31pr, 120 m above sea level", take: { grid: "FN31pr", height_m: 120 } })
  assert.deepEqual(identityOffer(kept, { call: " n0call " })?.take, {})
})

test("units and theme are offered to an app that has them", () => {
  const look = { call: "N0CALL", grid: "", units: "imperial", theme: "night" }
  assert.deepEqual(identityOffer(look, { units: "metric", theme: "night" }), { text: "imperial units, the theme Night, red", take: { units: "imperial" } })
  assert.equal(identityOffer({ ...look, units: "feet", theme: "later" }, { units: "metric", theme: "deep" }), null)
})

test("nothing is offered when nothing was written", () => {
  assert.equal(identityOffer(null, { call: "" }), null)
  assert.equal(identityOffer({ call: "", grid: "" }, { call: "N0CALL", grid: "FN31", height_m: null }), null)
  assert.equal(identityOffer({ call: "", grid: "FN31" }, { call: "" }), null)
})
