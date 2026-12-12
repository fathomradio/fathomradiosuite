import { test } from "node:test"
import assert from "node:assert/strict"
import { diagnosticsText } from "./src/diagnostics.ts"
import { DEFAULT_PREFS, readPrefs, writePrefs } from "./src/prefs.ts"
import { isSoftwareRenderer, rendererLine } from "./src/waterfall-gl.ts"

test("the waterfall renderer setting defaults to auto and keeps a saved choice", () => {
  assert.equal(DEFAULT_PREFS.waterfallRenderer, "auto")
  assert.equal(readPrefs("{}").waterfallRenderer, "auto")
  assert.equal(readPrefs(writePrefs({ ...DEFAULT_PREFS, waterfallRenderer: "cpu" })).waterfallRenderer, "cpu")
  assert.equal(readPrefs(writePrefs({ ...DEFAULT_PREFS, waterfallRenderer: "gpu" })).waterfallRenderer, "gpu")
  assert.equal(readPrefs('{"waterfallRenderer":"vulkan"}').waterfallRenderer, "auto")
})

test("software renderers are recognised by name", () => {
  for (const name of [
    "ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver)",
    "llvmpipe (LLVM 17.0.6, 256 bits)",
    "Mesa softpipe",
    "ANGLE (Microsoft, Microsoft Basic Render Driver Direct3D11 vs_5_0 ps_5_0, D3D11)",
    "GDI Generic",
  ])
    assert.ok(isSoftwareRenderer(name), name)
  for (const name of ["V3D 7.1", "Apple M2", "ANGLE (Intel, Intel(R) UHD Graphics 620 Direct3D11 vs_5_0 ps_5_0, D3D11)", "AMD Radeon RX 6600 (radeonsi, navi23, LLVM 17.0.6, DRM 3.54)"])
    assert.ok(!isSoftwareRenderer(name), name)
})

test("settings and diagnostics say what draws the waterfall and why", () => {
  assert.equal(rendererLine(null), "Now: not drawn yet.")
  assert.equal(rendererLine({ setting: "auto", active: "gpu", detail: "V3D 7.1", measuring: false }), "Now: GPU, V3D 7.1.")
  assert.equal(rendererLine({ setting: "auto", active: "cpu", detail: "the GPU context was lost", measuring: false }), "Now: CPU, the GPU context was lost.")
  assert.match(rendererLine({ setting: "auto", active: "cpu", detail: "V3D 7.1", measuring: true }), /comparing the GPU \(V3D 7\.1\) with the CPU/)
  const page = {
    live: false,
    input: "",
    sampleRate: null,
    squelchDb: 3,
    sensitivity: 1,
    pitchHz: 700,
    sideband: "cw",
    dialReference: "auto",
    dialKhz: 7025,
    maxFps: 0,
    counters: null,
    renderer: { setting: "auto" as const, active: "cpu" as const, detail: "software renderer (llvmpipe)", measuring: false },
  }
  assert.match(diagnosticsText(page, null), /waterfall drawing: set to auto\. Now: CPU, software renderer \(llvmpipe\)\./)
})
