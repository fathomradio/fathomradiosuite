import assert from "node:assert/strict"
import { test } from "node:test"
import { checkPartner, choose, parsePartner, partnerLine, pastePartners, picked, type Partner } from "./partners.ts"
import type { Pass } from "./passes.ts"

const partner = (over: Partial<Partner> = {}): Partner => ({ call: "N0CALL", grid: "FN31pr", heightM: 0, minElevation: 0, notes: "", active: true, ...over })
const pass = (satellite: number, start: number) => ({ satellite, start, end: start + 600 }) as Pass

test("a line gives call and grid, then height, elevation and notes with their units", () => {
  assert.deepEqual(parsePartner("n0call fn31PR"), partner())
  assert.deepEqual(parsePartner("N0CALL, FN31pr, 400 ft, 5°, FM only, evenings"), partner({ heightM: 122, minElevation: 5, notes: "FM only, evenings" }))
  assert.deepEqual(parsePartner("K1ABC/P\tFN31\t120m\t2.5 deg"), partner({ call: "K1ABC/P", grid: "FN31", heightM: 120, minElevation: 2.5 }))
  assert.deepEqual(parsePartner("N0CALL FN31pr 7 meters of cable"), partner({ notes: "7 meters of cable" }))
  for (const bad of ["", "N0CALL", "FN31 N0CALL", "HELLO FN31", "N0CALL ZZ99", "N0CALL FN3", "N0CALL FN31 99000 m", "N0CALL FN31 80°"])
    assert.equal(parsePartner(bad), null, bad)
})

test("a copied line reads back the same", () => {
  const p = partner({ heightM: 120, minElevation: 5, notes: "FM" })
  assert.equal(partnerLine(p), "N0CALL FN31pr 120 m 5° FM")
  assert.deepEqual(parsePartner(partnerLine(p)), p)
  assert.deepEqual(checkPartner(JSON.parse(JSON.stringify(p))), p)
  assert.equal(checkPartner({ call: "N0CALL" }), null)
})

test("pasted lines add partners or update them by call", () => {
  const old = [partner({ notes: "FM", active: false }), partner({ call: "K1ABC" })]
  const { partners, bad } = pastePartners(old, "N0CALL FN31 5°\r\n\nnonsense\nK1AMXT FN31aa note")
  assert.deepEqual(partners, [
    partner({ grid: "FN31", minElevation: 5, notes: "FM", active: false }), partner({ call: "K1ABC" }), partner({ call: "K1AMXT", grid: "FN31aa", notes: "note" }),
  ])
  assert.deepEqual(bad, ["nonsense"])
})

test("the selection follows the operator's choice", () => {
  const passes = [pass(1, 100), pass(2, 200), pass(1, 7000), pass(2, 7100)]
  const shared = (p: Pass) => p === passes[1] || p === passes[2]
  const pick = (...a: [Pass | null, Pass | undefined, "next" | "first" | "only", boolean]) => choose(passes, ...a, shared)
  assert.equal(pick(null, undefined, "next", false), passes[0])
  assert.equal(pick(null, undefined, "first", false), passes[1])
  assert.equal(pick(passes[0]!, passes[0], "first", false), passes[0], "a chosen pass stays")
  // The chosen pass has set.
  assert.equal(pick(pass(2, -900), undefined, "next", true), passes[1])
  assert.equal(pick(pass(1, -900), undefined, "first", true), passes[2])
  assert.equal(pick(pass(2, -900), undefined, "next", false), passes[0])
  assert.equal(pick(pass(9, -900), undefined, "next", true), passes[0])
  assert.equal(choose(passes, null, undefined, "first", false, () => false), passes[0])
  assert.deepEqual(picked(passes, "only", shared), [passes[1], passes[2]])
  assert.equal(picked(passes, "first", shared).length, 4)
})
