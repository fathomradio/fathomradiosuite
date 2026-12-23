import assert from "node:assert/strict"
import { test } from "node:test"

import { flagOf } from "./flags.ts"

test("entities show the flag they are under", () => {
  const letters = (name: string) => [...flagOf(name)].map((c) => String.fromCharCode(c.codePointAt(0)! - 0x1f1a5)).join("")
  for (const [name, code] of [
    ["United States", "US"], ["Hawaii", "US"], ["Fed. Rep. of Germany", "DE"], ["Vietnam", "VN"], ["Yemen", "YE"], ["Serbia", "RS"], ["Curacao", "CW"], ["Zimbabwe", "ZW"], ["Vanuatu", "VU"],
    ["St. Lucia", "LC"], ["Cote d'Ivoire", "CI"], ["St. Paul Island", "CA"], ["St. Peter & St. Paul", "BR"], ["Cocos Island", "CR"], ["Cocos (Keeling) Islands", "CC"], ["Northern Ireland", "GB"],
  ])
    assert.equal(letters(name), code, name)
  assert.equal(flagOf("Scotland"), "🏴󠁧󠁢󠁳󠁣󠁴󠁿")
  // Claimed by several, or not a country at all.
  assert.equal(flagOf("Spratly Islands"), "")
  assert.equal(flagOf("Nowhere"), "")
})
