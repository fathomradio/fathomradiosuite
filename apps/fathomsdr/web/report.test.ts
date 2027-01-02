import assert from "node:assert/strict"
import { test } from "node:test"
import { sdrReport } from "./report.ts"

const receiver = { id: 1, dialHz: 7_030_000, widthHz: 500, mode: "cw" as const, squelch: false, blanker: false, reduceDb: 0, us75: false, mono: false, volume: 1, muted: true }

test("the report says what is open and not where it was received", () => {
  const info = { rate: 48_000, format: "cu8", sampleBytes: 2, segments: [{ start: 0, centerHz: 7_074_000, utcMs: 0, gainDb: 20, lost: true }, { start: 9, centerHz: 7_074_000, utcMs: 0, gainDb: 20, lost: true }] }
  const text = sdrReport({ version: "0.1.0", open: { info, total: 480_000, made: false }, receivers: [receiver], problem: "K1ABC.sigmf-data could not be read" }, Date.UTC(2026, 11, 24, 12), "WebKit")
  assert.match(text, /^FathomSDR 0\.1\.0\nMade 2026-12-24 12:00 UTC\nWindow: WebKit\nRecording: opened from a file\nSamples: cu8, 48000 a second\n/)
  assert.match(text, /Parts: 2, 1 after lost samples\nReceivers: cw 500 Hz, muted\n\n- Page: problem: \[call\]\.sigmf-data could not be read\n/)
  assert.doesNotMatch(text, /K1ABC|70[37]/)
  assert.match(sdrReport({ version: "1", open: null, receivers: [], problem: "" }, 0, "E"), /Recording: none\n\n- Page: no problem/)
})
