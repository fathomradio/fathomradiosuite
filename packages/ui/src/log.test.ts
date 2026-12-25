import assert from "node:assert/strict"
import { test } from "node:test"

import { logText } from "./log.ts"

test("a copy of the log keeps its times and leaves out who and where", () => {
  const text = logText({ file: "/home/someone/log/app.log", problem: null, lines: [
    "2026-12-25T15:28:44Z INFO  app: app 0.1.0 started",
    "2026-12-25T15:28:45Z WARN  window: K1ABC in FN31pr was not reached at 192.168.1.20:7330",
    "                     the same 3 more times",
    "2026-12-25T15:28:46Z ERROR files: cannot open /home/someone/a b.txt for Example Name",
  ] }, ["Example Name"])
  assert.equal(text, [
    "2026-12-25T15:28:44Z INFO  app: app 0.1.0 started",
    "2026-12-25T15:28:45Z WARN  window: [call] in [grid] was not reached at [address]",
    "                     the same 3 more times",
    "2026-12-25T15:28:46Z ERROR files: cannot open [file] b.txt for [own]",
    "",
  ].join("\n"))
})
