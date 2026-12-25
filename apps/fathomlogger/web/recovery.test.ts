import assert from "node:assert/strict"
import { test } from "node:test"

import type { Recovery } from "./api.ts"
import { recoveryLines } from "./recovery.ts"

const whole: Recovery = { folder: "/media/stick/x", contacts: 1204, lacks: 0, station: "K1AMXT", countries: true, lists: ["parks"], programs: ["fathomlogger_1.deb"], damaged: [] }

test("a whole stick says what it has", () => {
  assert.deepEqual(recoveryLines(whole), { good: true, lines: ["1,204 contacts", "Station K1AMXT", "Country file, Parks", "Installers: fathomlogger_1.deb"] })
})

test("a stick that lacks contacts, installers or whole files is not good", () => {
  const old = recoveryLines({ ...whole, lacks: 1, programs: [], lists: [], countries: false })
  assert.equal(old.good, false)
  assert.deepEqual(old.lines.slice(1), ["1 contact of this log is not on it. Make a new one", "Station K1AMXT", "No installers. The spare computer needs FathomLogger on it already"])
  const broken = recoveryLines({ ...whole, contacts: null, station: null, damaged: ["log.adi"] })
  assert.equal(broken.good, false)
  assert.ok(broken.lines.includes("Missing or damaged: log.adi"))
})
