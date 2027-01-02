import { test } from "node:test"
import assert from "node:assert/strict"
// @ts-expect-error plain JS worklet module
import { AGC_MAX_GAIN, AGC_TARGET, CwAgc, agcGain } from "./src/agc-worklet.js"

const RATE = 8000
const db = (x: number) => 20 * Math.log10(x)

/** Keyed 600 Hz tone: dit 60 ms (20 WPM), pattern of "1" marks and "0" gaps per dit. */
function keyed(pattern: string, amplitude: number, noise = 0, seed = 1): Float32Array {
  const dit = Math.round(RATE * 0.06)
  const out = new Float32Array(pattern.length * dit)
  let s = seed
  const rand = () => {
    s = (s * 1103515245 + 12345) & 0x7fffffff
    return s / 0x7fffffff - 0.5
  }
  for (let n = 0; n < out.length; n += 1) {
    const on = pattern[Math.floor(n / dit)] === "1"
    out[n] = (on ? amplitude * Math.sin((2 * Math.PI * 600 * n) / RATE) : 0) + noise * rand()
  }
  return out
}

function run(agc: CwAgc, input: Float32Array, gains?: number[]): Float32Array {
  const out = new Float32Array(input.length)
  for (let at = 0; at < input.length; at += 128) {
    const end = Math.min(at + 128, input.length)
    agc.run(input.subarray(at, end), out.subarray(at, end))
    gains?.push(agcGain(agc))
  }
  return out
}

const peak = (x: Float32Array, from = 0, to = x.length) => {
  let m = 0
  for (let n = from; n < to; n += 1) m = Math.max(m, Math.abs(x[n]))
  return m
}

// CQ CQ in dits: 1 = mark, 0 = gap.
const CQ = "11101011101000111011101011100000001110101110100011101110101110000000"

for (const amplitude of [0.002, 0.05, 0.9]) {
  test(`a station at ${db(amplitude).toFixed(0)} dBFS comes out at the target, with no overshoot`, () => {
    const agc = new CwAgc(RATE)
    const out = run(agc, keyed(CQ, amplitude))
    const level = peak(out, out.length / 2)
    assert.ok(Math.abs(db(level / AGC_TARGET)) < 1, `level ${db(level / AGC_TARGET).toFixed(2)} dB from target`)
    // Even the very first dit, out of silence, is turned down in time.
    assert.ok(peak(out) < AGC_TARGET * 1.12, `first-dit peak ${db(peak(out) / AGC_TARGET).toFixed(2)} dB over target`)
  })
}

test("the gain holds through character and word gaps, so the noise does not swell", () => {
  const agc = new CwAgc(RATE)
  const gains: number[] = []
  const input = keyed(CQ.repeat(4), 0.3, 0.02)
  run(agc, input, gains)
  // After the first character, the gain wanders less than 1 dB.
  const settled = gains.slice(Math.floor(gains.length / 8)).map(db)
  const spread = Math.max(...settled) - Math.min(...settled)
  assert.ok(spread < 1, `gain moved ${spread.toFixed(2)} dB while the station sent`)
})

test("after the station stops, the gain rises slowly and never past the limit", () => {
  const agc = new CwAgc(RATE)
  run(agc, keyed(CQ, 0.5))
  const before = agcGain(agc)
  run(agc, new Float32Array(RATE / 2)) // still inside the 1 s hang (the call ended with a gap)
  assert.ok(Math.abs(db(agcGain(agc) / before)) < 6, "held during the hang")
  run(agc, new Float32Array(RATE * 2))
  const risen = db(agcGain(agc) / before)
  assert.ok(risen > 20 && risen < 50, `rose ${risen.toFixed(1)} dB in 2 s`)
  run(agc, new Float32Array(RATE * 10))
  assert.ok(Math.abs(agcGain(agc) - AGC_MAX_GAIN) < 1, "an empty band is boosted at most to the limit")
})

test("a weak station after a loud one is found again", () => {
  const agc = new CwAgc(RATE)
  run(agc, keyed(CQ, 0.8))
  const out = run(agc, keyed("0".repeat(80) + CQ.repeat(2), 0.01))
  const tail = peak(out, out.length - out.length / 4)
  assert.ok(Math.abs(db(tail / AGC_TARGET)) < 1.5, `weak station at ${db(tail / AGC_TARGET).toFixed(1)} dB from target`)
})

test("switched off, the AGC passes audio unchanged (only delayed)", () => {
  const agc = new CwAgc(RATE)
  agc.enabled = false
  const input = keyed(CQ, 0.3)
  const out = run(agc, input)
  const lag = Math.round(RATE * 0.005)
  for (let n = lag; n < input.length; n += 97) assert.equal(out[n], input[n - lag])
})

test("after a hop (reset), a weak station is at full level straight away", () => {
  const agc = new CwAgc(RATE)
  run(agc, keyed(CQ, 0.8))
  agc.reset()
  const out = run(agc, keyed(CQ, 0.003))
  const level = peak(out, out.length / 3)
  assert.ok(Math.abs(db(level / AGC_TARGET)) < 1, `weak station ${db(level / AGC_TARGET).toFixed(1)} dB from target`)
  // A loud one right after a reset is still caught by the look-ahead.
  agc.reset()
  const loud = run(agc, keyed(CQ, 0.9))
  assert.ok(peak(loud) < AGC_TARGET * 1.12, `loud after reset ${db(peak(loud) / AGC_TARGET).toFixed(2)} dB over`)
})
