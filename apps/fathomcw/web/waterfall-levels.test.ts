import { test } from "node:test"
import assert from "node:assert/strict"
import { ColumnRing } from "./src/column-ring.ts"
import type { Analysis } from "./src/types.ts"
import { paintPassband } from "./src/waterfall.ts"
import { DEFAULT_WATERFALL, type WaterfallView } from "./src/waterfall-view.ts"

const BINS = 8
const ROWS = 60
const RANGE: [number, number] = [-140, -13]

/** A WebGL2 context that keeps each row's range and the level window. */
function fakeGl() {
  const ranges = new Float32Array(ROWS * 2)
  const window: Record<string, number> = {}
  const own: Record<string, unknown> = {
    RG: "RG",
    NO_ERROR: 0,
    getError: () => 0,
    isContextLost: () => false,
    getExtension: () => null,
    getParameter: () => 4096,
    getShaderParameter: () => true,
    getProgramParameter: () => true,
    getUniformLocation: (_program: unknown, name: string) => name,
    uniform1f: (name: string, value: number) => (window[name] = value),
    texSubImage2D: (_target: unknown, _level: number, x: number, _y: number, _w: number, _h: number, format: unknown, _type: unknown, data: Float32Array) => {
      if (format === "RG") ranges.set(data, x * 2)
    },
  }
  const gl = new Proxy(own, { get: (target, name) => (name in target ? target[name as string] : () => ({})) })
  /** Where a byte of ring row `y` falls between the darkest and the brightest level, as the shader works it out. */
  const place = (y: number, byte: number) => {
    const [low, high] = [ranges[y * 2], ranges[y * 2 + 1]]
    return (low + (byte * (high - low)) / 255 - window.uLo) / (window.uHi - window.uLo)
  }
  return { gl, place }
}

function painter() {
  const { gl, place } = fakeGl()
  const context2d = new Proxy({}, { get: () => () => {}, set: () => true })
  const canvas = (context: unknown) =>
    ({ clientWidth: BINS, clientHeight: ROWS, width: 0, height: 0, style: {}, addEventListener() {}, getContext: () => context }) as unknown as HTMLCanvasElement
  const top = canvas(context2d)
  const glCanvas = canvas(gl)
  Object.assign(gl, { canvas: glCanvas })
  const ring = new ColumnRing()
  ring.reset(BINS, ROWS)
  const analysis = { spectrogram: { bins: BINS, binHz: 10, freqMinHz: 0, columnCount: 0, columns: [], ring } } as unknown as Analysis
  const paint = (view: WaterfallView) => paintPassband(top, null, analysis, [], { view, palette: new Uint32Array(256), paletteId: "test", renderer: "gpu", glCanvas })
  /** One more line of flat noise. Returns its byte. */
  const hear = (view: WaterfallView, noiseDb: number) => {
    const byte = Math.round(((noiseDb - RANGE[0]) / (RANGE[1] - RANGE[0])) * 255)
    ring.push(new Uint8Array(BINS).fill(byte), 1, RANGE)
    paint(view)
    return byte
  }
  return { hear, paint, place }
}

const view: WaterfallView = { ...DEFAULT_WATERFALL, history: ROWS, fit: false, wfAutoMinDb: 0, wfAutoMaxDb: 40, wfMinDb: -120, wfMaxDb: -40 }
const near = (actual: number, expected: number) => assert.ok(Math.abs(actual - expected) < 0.01, `${actual} is not near ${expected}`)

test.before(() => Object.assign(globalThis, { window: { devicePixelRatio: 1 } }))
test.after(() => Reflect.deleteProperty(globalThis, "window"))

test("on the GPU a change of the noise leaves the lines already drawn alone", () => {
  for (const change of [15, -15, 6]) {
    const { hear, place } = painter()
    // The first line stands at the bottom of the ring.
    const first = hear(view, -100)
    near(place(ROWS - 1, first), 0)
    for (let n = 0; n < 20; n += 1) hear(view, -100 + change)
    near(place(ROWS - 1, first), 0)
    near(place(ROWS - 1, first + 40), 0.5)
  }
})

test("on the GPU the operator's levels still reach the lines already drawn", () => {
  const { hear, paint, place } = painter()
  const first = hear(view, -100)
  hear(view, -85)
  paint({ ...view, wfAutoMinDb: -40 })
  near(place(ROWS - 1, first), 0.5)
  // Fixed levels count from 0 dBFS.
  paint({ ...view, autoRange: false })
  near(place(ROWS - 1, first), 0.25)
  hear({ ...view, autoRange: false }, -60)
  near(place(ROWS - 1, first), 0.25)
  // Following the noise again starts from the noise of now, -60 dBFS.
  paint(view)
  near(place(ROWS - 1, first), -1)
})
