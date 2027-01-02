import assert from "node:assert/strict"
import { test } from "node:test"

import { about, supportReport } from "./support.ts"

test("the report says how the app stands", () => {
  const text = supportReport({
    now: Date.UTC(2026, 11, 24, 12, 5), engine: "WebKit", offline: false, station: true, radio: "answers",
    facts: { version: "0.1.0", os: "linux", arch: "x86_64", contacts: 12_345, path: "/home/alex/log.db" },
    parts: [{ name: "LoTW", on: true, waiting: 3, problem: "K1ABC refused" }, { name: "QRZ", on: false }, { name: "Parks", problem: "HTTP 500" }, { name: "Backup", problem: "" }],
    known: ["N0CALL"],
  })
  assert.match(text, /^FathomLogger 0\.1\.0 on linux x86_64\nMade 2026-12-24 12:05 UTC\n/)
  assert.match(text, /Log: about 10,000 contacts/)
  assert.match(text, /- LoTW: on, 3 waiting, problem: \[call\] refused\n- QRZ: off\n- Parks: problem: HTTP 500\n- Backup: no problem\n/)
  assert.doesNotMatch(text, /alex|N0CALL|K1ABC/)
  assert.equal(about(7), "under 100")
})
