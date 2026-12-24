import assert from "node:assert/strict"
import { test } from "node:test"

import { redact, reportText } from "./support.ts"

test("nothing in a problem tells who, where or which computer", () => {
  const said = (text: string) => redact(text, ["N0CALL", "FN31", "Alex Example", "/home/alex/log.db", "", null, "ab"])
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
  const text = reportText({
    app: "FathomExample 0.1.0 on linux x86_64", now: Date.UTC(2026, 11, 24, 12, 5), engine: "WebKit", known: ["N0CALL"],
    facts: [["Station program", "connected"], ["Radio", "answers"]],
    parts: [{ name: "Upload", on: true, waiting: 3, failed: 1, problem: "K1ABC refused by N0CALL" }, { name: "List", on: false }, { name: "Backup", problem: "" }],
  })
  assert.equal(text, [
    "FathomExample 0.1.0 on linux x86_64", "Made 2026-12-24 12:05 UTC", "Window: WebKit", "Station program: connected", "Radio: answers", "",
    "- Upload: on, 3 waiting, 1 failed, problem: [call] refused by [own]", "- List: off", "- Backup: no problem", "", "What happened (write it here):", "",
  ].join("\n"))
  assert.match(reportText({ app: "A", now: 0, engine: "B", facts: [], parts: [] }), /Window: B\n\nWhat happened/)
})
