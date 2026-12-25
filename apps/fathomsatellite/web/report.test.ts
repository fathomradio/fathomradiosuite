import assert from "node:assert/strict"
import { test } from "node:test"
import type { Status } from "./remote.ts"
import { own, satelliteReport } from "./report.ts"
import { parseSettings } from "./settings.ts"

test("the report says how the planner stands and not who uses it", () => {
  const settings = { ...parseSettings(null), call: "N0CALL", grid: "FN31", partners: [{ call: "K1ABC", grid: "FN32", heightM: 0, minElevation: 0, notes: "", active: true }] }
  const status = {
    daily: true, offline: false, folder: "/home/alex/satellites", push: { site: "push.example.org", sent: { good: null, error: "https://push.example.org/alex said 403" } },
    follow: { phase: "idle" },
    feeds: [{ name: "Elements", on: true, own: false, local: false, error: null }, { name: "Alex's file", on: true, own: true, local: true, error: "cannot open /home/alex/my.tle" }, { name: "Unused", on: false, error: null }],
  } as unknown as Status
  const text = satelliteReport({ version: "0.1.0", settings, sources: 1, satellites: 97, passes: 12, example: false, lost: false, status, problems: ["Line 3 of N0CALL is short"] }, Date.UTC(2026, 11, 24, 12), "WebKit")
  assert.match(text, /^FathomSatellite 0\.1\.0\nMade 2026-12-24 12:00 UTC\nWindow: WebKit\nRuns: in the local app\nInternet: allowed\n/)
  assert.match(text, /- Problem 1: problem: Line 3 of \[own\] is short\n- Elements: on\n- Own source 2: on, problem: cannot open \[file\]\n- Announcements sent on: on, problem: \[address\] said 403\n/)
  assert.doesNotMatch(text, /alex|N0CALL|K1ABC|FN3|example\.org|Unused/i)
  assert.deepEqual(own(settings), ["N0CALL", "FN31", "K1ABC", "FN32"])
  assert.match(satelliteReport({ version: "1", settings, sources: 0, satellites: 0, passes: null, example: true, lost: false, status: null, problems: [] }, 0, "E"), /Runs: as a page\nInternet: not used by the page\nSources: 0, and the example is shown/)
})
