import assert from "node:assert/strict"
import { test } from "node:test"

import { digitalReport } from "./report.ts"
import { DEFAULTS } from "./settings.ts"

test("the report says how the app stands and not who uses it", () => {
  const settings = { ...DEFAULTS, mode: "ft8", source: "device" as const, device: "Headset of Alex Example", running: true, radio: true, mail: true, mailCall: "N0CALL-7", pictureFolder: "/home/alex/pictures", output: { kind: "device" as const, name: "Headset of Alex Example" } }
  const text = digitalReport({
    settings, rateHz: 48_000, radio: { connected: true, stale: true, why: "no answer from 192.168.1.20:4532" },
    problem: "cannot save /home/alex/pictures/a.png", files: null, mail: "N0CALL-7 has no path", unshared: null, winlink: true, known: ["N0CALL", "FN31", "Alex"],
  }, Date.UTC(2026, 11, 24, 12), "WebKit")
  assert.match(text, /^FathomDigital \d+\.\d+\.\d+\nMade 2026-12-24 12:00 UTC\nWindow: WebKit\nMode: ft8\nSource: a sound device\nAudio: 48000 Hz\n/)
  assert.match(text, /\nRadio: does not answer\n/)
  assert.match(text, /- Receiver: on, problem: cannot save \[file\]\n- Radio: on, problem: no answer from \[address\]\n/)
  assert.doesNotMatch(text, /alex|N0CALL|FN31|192\.168/i)
})
