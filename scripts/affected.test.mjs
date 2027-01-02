import assert from "node:assert/strict"
import test from "node:test"

import { affected } from "./affected.mjs"

const suite = {
  apps: ["fathomcw", "fathomlogger", "fathommodem"],
  shells: ["fathomcw", "fathomlogger"],
  crates: {
    "fathom-rig": { folder: "crates/fathom-rig", uses: [] },
    "fathom-client": { folder: "crates/fathom-client", uses: ["fathom-rig"] },
    "fathom-adif": { folder: "crates/fathom-adif", uses: [] },
    "fathommodem": { folder: "apps/fathommodem/crates/fathommodem", uses: ["fathom-client"] },
    "fathomlogger-core": { folder: "apps/fathomlogger/crates/fathomlogger-core", uses: ["fathom-adif"] },
    "fathomlogger-desktop": { folder: "apps/fathomlogger/src-tauri", uses: ["fathomlogger-core"] },
    "fathom-desktop": { folder: "apps/fathomcw/src-tauri", uses: [] },
  },
  pages: { "@fathom/theme": [], "@fathom/map": ["@fathom/theme"], fathomlogger: ["@fathom/map"], fathomcw: ["@fathom/theme"] },
}
const of = (...files) => affected(files, suite)

test("a change in an app stays there", () => {
  const found = of("apps/fathommodem/crates/fathommodem/src/main.rs")
  assert.deepEqual([found.rust, found.web, found.shell, found.website, found.deny], [["fathommodem"], [], [], false, false])
})
test("a shared crate reaches its users over several steps", () => {
  assert.deepEqual(of("crates/fathom-rig/src/lib.rs").rust, ["shared", "fathommodem"])
  const adif = of("crates/fathom-adif/src/lib.rs")
  assert.deepEqual([adif.rust, adif.shell], [["shared", "fathomlogger"], ["fathomlogger"]])
})
test("a shared package reaches the pages that use it", () => {
  assert.deepEqual(of("packages/map/src/geo.ts").web, ["shared", "fathomlogger"])
  assert.deepEqual(of("packages/theme/src/theme.css").web, ["shared", "fathomcw", "fathomlogger"])
})
test("only a desktop window", () => {
  const found = of("apps/fathomcw/src-tauri/src/main.rs")
  assert.deepEqual([found.rust, found.shell], [[], ["fathomcw"]])
})
test("texts of the suite and the website", () => {
  assert.deepEqual(of("docs/roadmap.md").rust, [])
  assert.equal(of("website/src/App.tsx").website, true)
})
test("lock files and an unknown base check everything", () => {
  for (const found of [of("Cargo.lock"), affected(null, suite)]) {
    assert.deepEqual(found.rust, ["shared", "fathomcw", "fathomlogger", "fathommodem"])
    assert.equal(found.deny && found.website, true)
  }
})
