import assert from "node:assert/strict"
import { test } from "node:test"

import type { ShareView } from "./api.ts"
import { computerLine, copiesLine, readShare, saveShare, shareBadge, shareProblem, shareSetup } from "./share.ts"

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
  const share = { on: true, folder: null, label: "", device: "0".repeat(16), since: "2026-12-17T00:00" }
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
