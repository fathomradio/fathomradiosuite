import assert from "node:assert/strict"
import { test } from "node:test"
import { readFile } from "node:fs/promises"
import init, { SpectrumEngine } from "./src/pkg/fathom_wasm.js"
import { recordingIsIq, spotKhz } from "./src/tune.ts"
import type { Analysis } from "./src/types.ts"

await init({ module_or_path: await readFile(new URL("./src/pkg/fathom_wasm_bg.wasm", import.meta.url)) })

test("the live waterfall of receiver audio is not taken for I/Q", () => {
  for (const rate of [8000, 48000, 192000]) {
    for (const iq of [false, true]) {
      for (const size of [512, 4096, 65536]) {
        const engine = new SpectrumEngine(rate, iq, size, "hann", 15)
        const analysis = { spectrogram: { freqMinHz: engine.freq_min_hz(), binHz: engine.bin_hz() } } as Analysis
        assert.equal(recordingIsIq(analysis), iq, `${rate} Hz, I/Q ${iq}, FFT ${size}`)
        engine.free()
      }
    }
  }
  assert.equal(recordingIsIq(null), false)
  assert.equal(spotKhz(7_000_000, 700, { pitchHz: 600, sideband: "cw", dialReference: "carrier", iq: false }), 7000.1)
})
