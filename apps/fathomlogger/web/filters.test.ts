import assert from "node:assert/strict"
import { test } from "node:test"

import { filterOf, withFilter } from "./filters.ts"

test("a filter is set, changed and taken out without touching other words", () => {
  let query = withFilter("tnx FN31", "band", "20M")
  assert.equal(query, "tnx FN31 band:20M")
  query = withFilter(withFilter(query, "county", " New  Haven"), "band", "40M")
  assert.equal(query, "tnx FN31 band:40M county:New_Haven")
  assert.equal(filterOf(query, "county"), "New Haven")
  assert.equal(filterOf(withFilter("", "county", "New "), "county"), "New ", "a second word can be typed")
  assert.equal(withFilter("x", "county", "  "), "x")
  assert.equal(filterOf("BAND:20m", "band"), "20m")
  assert.equal(filterOf(query, "park"), "")
  assert.equal(withFilter(query, "band", ""), "tnx FN31 county:New_Haven")
  assert.equal(withFilter("band:20m x band:40m", "band", "10M"), "band:10M x", "a repeated filter finds nothing, so one is left")
})
