import assert from "node:assert/strict"
import { test } from "node:test"

import type { LiveView, ShareView } from "./api.ts"
import { computerLine, copiesLine, liveBadge, liveComputer, liveCopies, liveLine, liveSetup, readShare, saveShare, shareBadge, shareProblem, shareSetup, spokenCode, withJoined } from "./share.ts"

const view = (over: Partial<ShareView> = {}): ShareView => ({
  joined: 0, added: 0, updated: 0, shared: 3, conflicts: 0, onlyHere: 0, computers: [{ name: "Tent 2", behind: 0 }], problems: [], ...over,
})

test("the settings survive, and this computer keeps its id", () => {
  const saved = new Map<string, string>()
  const store = { getItem: (k: string) => saved.get(k) ?? null, setItem: (k: string, v: string) => void saved.set(k, v) }
  const first = readShare(store, new Date("2026-12-17T19:44:00Z"))
  assert.match(first.device, /^[0-9a-f]{16}$/)
  assert.deepEqual([first.on, first.since], [false, "2026-12-17T00:00"])
  const chosen = { ...first, on: true, folder: "/media/stick", label: " Tent 1 " }
  saveShare(store, chosen)
  assert.deepEqual(readShare(store), chosen)
  store.setItem([...saved.keys()][0], "not json")
  assert.equal(readShare(store).on, false)
})

test("sharing needs a key, a folder and a name", () => {
  const share = { on: true, way: "folder" as const, address: "", joined: [], folder: null, label: "", device: "0".repeat(16), since: "2026-12-17T00:00" }
  assert.match(shareProblem(share, null)!, /key/)
  assert.match(shareProblem(share, "k")!, /folder/)
  assert.match(shareProblem({ ...share, folder: "f" }, "k")!, /Name/)
  assert.match(shareProblem({ ...share, folder: "f", label: "a/b" }, "k")!, /Name/)
  assert.equal(shareSetup(share, "k"), null)
  assert.equal(shareSetup({ ...share, folder: "f", label: " Tent 1 " }, "k")!.label, "Tent 1")
})

test("a contact on one computer never reads as copied", () => {
  assert.match(copiesLine(view()), /each on at least two/)
  assert.match(copiesLine(view({ onlyHere: 1 })), /1 contact is only on this computer/)
  assert.match(copiesLine(view({ computers: [], onlyHere: 3 })), /No other computer/)
  assert.equal(computerLine({ name: "Tent 2", behind: 2 }), "Tent 2: 2 contacts behind when it last wrote")
  assert.equal(shareBadge(false, view(), null), "")
  assert.equal(shareBadge(true, view(), "gone"), "not reached")
  assert.equal(shareBadge(true, view({ onlyHere: 2 }), null), "2 only here")
  assert.equal(shareBadge(true, view({ onlyHere: 2, conflicts: 1 }), null), "1 to settle")
  assert.equal(shareBadge(true, view(), null), "all copied")
})

const live = (over: Partial<LiveView> = {}): LiveView => ({
  state: "together", problem: null, address: "192.168.1.20:7330", fingerprint: "AB", lead: "Lead tent", invitation: null, asking: [],
  computers: [{ id: "1", name: "Tent 2", behind: 0, heard: 1, own: true }], shared: 3, onlyHere: 0, conflicts: 0, verified: false, changes: 0, direct: false, keyFile: null, ...over,
})

test("live sharing is off until chosen, and needs what its way needs", () => {
  const store = { getItem: () => null, setItem: () => {} }
  const share = { ...readShare(store, new Date("2026-12-22T01:00:00Z")), label: " Tent 1 " }
  assert.deepEqual([share.way, share.on, share.joined], ["folder", false, []])
  const lead = { ...share, way: "lead" as const, on: true }
  assert.match(shareProblem(lead, null)!, /key/)
  assert.match(shareProblem(lead, "k")!, /address/)
  assert.equal(liveSetup(lead, "k"), null)
  const ready = { ...lead, address: " 192.168.1.20 " }
  assert.deepEqual(liveSetup(ready, "k"), { way: "lead", keyFile: "k", address: "192.168.1.20", label: "Tent 1", since: "2026-12-22T00:00" })
  assert.equal(liveSetup({ ...ready, on: false }, "k"), null)
  assert.equal(shareSetup({ ...ready, folder: "f" }, "k"), null, "one way at a time")
  const join = { ...share, way: "join" as const, on: true }
  assert.match(shareProblem(join, null)!, /Join/)
  assert.equal(liveSetup(withJoined(join, true), "k")!.keyFile, null)
  const direct = { ...share, way: "direct" as const, on: true }
  assert.match(shareProblem(direct, null)!, /key/)
  assert.match(shareProblem(withJoined(direct, true), null)!, /address/)
  const at = { ...direct, address: "10.0.0.2" }
  assert.deepEqual([liveSetup(at, "k")!.way, liveSetup(at, "k")!.keyFile], ["direct", "k"])
  assert.equal(liveSetup(withJoined(at, true), "k")!.keyFile, null, "the key of the log that was joined")
  // A coordinator that was joined says nothing about the other way.
  assert.equal(liveSetup({ ...withJoined(join, true), way: "direct", address: "10.0.0.2" }, "k")!.keyFile, "k")
  const both = withJoined({ ...withJoined(join, true), way: "direct" }, true)
  assert.deepEqual([both.joined, withJoined(both, false).joined, withJoined(both, false).on], [["join", "direct"], ["join"], false])
  const kept = { getItem: () => JSON.stringify({ ...both, joined: ["direct", "x"] }), setItem: () => {} }
  assert.deepEqual(readShare(kept, new Date()).joined, ["direct"])
})

test("live sharing never claims more copies than were confirmed", () => {
  assert.match(liveCopies(live({ onlyHere: 1 })), /1 contact not confirmed/)
  assert.match(liveCopies(live()), /at least two/)
  assert.match(liveCopies(live({ verified: true })), /same on all 2 computers/)
  assert.equal(liveBadge(true, live({ state: "lost", onlyHere: 2 }), null), "not reached, 2 only here")
  assert.equal(liveBadge(true, live({ state: "closed" }), null), "not shared")
  assert.equal(liveBadge(true, live({ state: "waiting" }), null), "waiting")
  assert.equal(liveBadge(true, live({ asking: [{ id: "2", name: "x", from: "y" }] }), null), "1 asks to join")
  assert.equal(liveBadge(true, live({ state: "open", computers: [], shared: 0 }), null), "nobody joined")
  assert.equal(liveBadge(true, live(), null), "all copied")
  assert.equal(liveBadge(false, live(), "x"), "")
  assert.match(liveLine(live({ state: "lost" })), /Lead tent does not answer/)
})

test("each computer says how far behind it is and when it was heard", () => {
  const c = { id: "2", name: "Tent 3", behind: 2, heard: 95, own: false }
  assert.equal(liveComputer(c), "Tent 3: 2 contacts behind, last heard 2 min ago")
  assert.equal(liveComputer({ ...c, behind: null, heard: null }), "Tent 3: not compared yet, not heard from yet")
  assert.equal(liveComputer({ ...c, behind: 0, heard: 3 }), "Tent 3: has everything, here now")
  assert.equal(spokenCode("ABCD2345"), "ABCD-2345")
})
