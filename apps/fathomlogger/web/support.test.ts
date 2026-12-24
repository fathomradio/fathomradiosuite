import assert from "node:assert/strict"
import { test } from "node:test"

import { about, redact, supportReport } from "./support.ts"

test("nothing in a problem tells who, where or which computer", () => {
  const said = (text: string) => redact(text, ["N0CALL", "FN31", "Alex Example", "/home/alex/log.db"])
  assert.equal(said("K1ABC/P was refused for n0call at FN31"), "[call] was refused for [own] at [own]")
  assert.equal(said("no answer from https://example.org/x?user=alex and 192.168.1.20:7320 or [fe80::1]:99"), "no answer from [address] and [address] or [address]")
  assert.equal(said("cannot open /home/alex/log.db"), "cannot open [own]")
  assert.equal(said("cannot open /var/lib/some/file.adi: missing"), "cannot open [file] missing")
  assert.equal(said("C:\\Users\\Alex\\log.db"), "[file]")
  assert.equal(said("write to alex@example.org, EM12ab"), "write to [mail] [grid]")
  assert.equal(said("Signed by Alex Example"), "Signed by [own]")
  // What helps stays.
  assert.equal(said("TQSL ended with code 9 after 30 s, HTTP 403"), "TQSL ended with code 9 after 30 s, HTTP 403")
})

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
