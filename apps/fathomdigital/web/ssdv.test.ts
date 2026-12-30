import assert from "node:assert/strict"
import { test } from "node:test"

import type { Heard } from "./api.ts"
import { ssdvName, ssdvText, takeSsdv, type Ssdv } from "./ssdv.ts"

const news = (part: object) => ({ type: "ssdv", number: 1, started_ms: 5, call: "N0CALL", picture: 3, width: 320, height: 240, packets: 1, missing: 0, ended: false, jpeg: "AAAA", ...part }) as Extract<Heard, { type: "ssdv" }>

test("a picture grows in its place, and says what is missing", () => {
  const all = [news({}), news({ number: 2 }), news({ packets: 12, missing: 2 }), news({ started_ms: 9 })].reduce<Ssdv[]>(takeSsdv, [])
  assert.deepEqual(all.map((p) => [p.key, p.packets]), [["5-1", 12], ["5-2", 1], ["9-1", 1]])
  assert.equal(ssdvText(all[0]!), "N0CALL, picture 3, 320 by 240: 12 packets, 2 missing, the end did not come yet")
  assert.equal(ssdvText({ ...all[1]!, ended: true }), "N0CALL, picture 3, 320 by 240: 1 packet, complete")
  assert.equal(ssdvName({ ...all[0]!, call: "N0?" }), "ssdv-N0_-3.jpg")
})
