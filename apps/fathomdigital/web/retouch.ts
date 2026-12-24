// Changes to how a picture looks. The picture that came is never changed.

export interface Touch {
  /** -100 to 100. */
  light: number
  /** -100 to 100. */
  contrast: number
  /** Stretch the darkest and lightest to black and white. */
  auto: boolean
  /** Spread the brightness evenly. */
  equal: boolean
  /** Each pixel takes the middle of the nine around it, which removes specks. */
  noise: boolean
  /** -2 is softest, 2 is sharpest. */
  sharp: number
  invert: boolean
}

export const PLAIN: Touch = { light: 0, contrast: 0, auto: false, equal: false, noise: false, sharp: 0, invert: false }

export const isPlain = (t: Touch) => (Object.keys(PLAIN) as (keyof Touch)[]).every((k) => t[k] === PLAIN[k])

/** Steps that can be taken back. */
const STEPS = 50

/** One step more. Moving the same slider further is still the same step. */
export function touched(steps: Touch[], part: Partial<Touch>): Touch[] {
  const next = { ...steps.at(-1)!, ...part }
  const before = steps.at(-2)
  const [key] = Object.keys(part) as (keyof Touch)[]
  const slides = Object.keys(part).length === 1 && typeof next[key!] === "number"
  const same = slides && before && (Object.keys(PLAIN) as (keyof Touch)[]).every((k) => (k === key ? before[k] !== steps.at(-1)![k] : before[k] === steps.at(-1)![k]))
  return [...(same ? steps.slice(0, -1) : steps), next].slice(-STEPS)
}

type Pixels = Uint8ClampedArray<ArrayBuffer>

const brightness = (p: Pixels, at: number) => Math.round(0.299 * p[at]! + 0.587 * p[at + 1]! + 0.114 * p[at + 2]!)

function middle(from: Pixels, width: number, height: number): Pixels {
  const out = new Uint8ClampedArray(from)
  const near = Array.from({ length: 9 }, () => 0)
  for (let y = 1; y < height - 1; y++)
    for (let x = 1; x < width - 1; x++)
      for (let c = 0; c < 3; c++) {
        const at = 4 * (y * width + x) + c
        let n = 0
        for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) near[n++] = from[at + 4 * (dy * width + dx)]!
        near.sort((a, b) => a - b)
        out[at] = near[4]!
      }
  return out
}

/** Mixes each pixel with the mean of its neighbors: toward it, or away. */
function sharpen(from: Pixels, width: number, height: number, amount: number): Pixels {
  const out = new Uint8ClampedArray(from)
  const share = amount < 0 ? amount / 2 : amount * 0.7
  for (let y = 0; y < height; y++)
    for (let x = 0; x < width; x++)
      for (let c = 0; c < 3; c++) {
        const at = 4 * (y * width + x) + c
        let sum = 0
        let count = 0
        for (let dy = -1; dy <= 1; dy++)
          for (let dx = -1; dx <= 1; dx++) {
            if (x + dx < 0 || x + dx >= width || y + dy < 0 || y + dy >= height) continue
            sum += from[at + 4 * (dy * width + dx)]!
            count++
          }
        out[at] = from[at]! + share * (from[at]! - sum / count)
      }
  return out
}

/** How many of the first `rows` have each brightness. */
function counts(p: Pixels, width: number, rows: number): number[] {
  const all = Array.from({ length: 256 }, () => 0)
  for (let at = 0; at < 4 * width * rows; at += 4) all[brightness(p, at)]!++
  return all
}

/** The picture with `touch`. Only its first `rows` came, so only they say how bright it is. */
export function retouch(rgba: Pixels, width: number, height: number, rows: number, touch: Touch): Pixels {
  if (isPlain(touch)) return rgba
  let out: Pixels = touch.noise ? middle(rgba, width, height) : new Uint8ClampedArray(rgba)
  if (touch.sharp) out = sharpen(out, width, height, touch.sharp)
  // One curve for all colors, so that none of them shifts.
  let curve = Array.from({ length: 256 }, (_, v) => v)
  const total = width * rows
  if (total > 0 && (touch.auto || touch.equal)) {
    const all = counts(out, width, rows)
    let sum = 0
    const below = all.map((n) => (sum += n))
    if (touch.equal) curve = below.map((n) => (255 * n) / total)
    else {
      // One pixel in a hundred at each end may be lost.
      const low = below.findIndex((n) => n > total / 100)
      const high = Math.max(low + 1, below.findIndex((n) => n >= total * 0.99))
      curve = curve.map((v) => (255 * (v - low)) / (high - low))
    }
  }
  const steep = touch.contrast >= 0 ? 1 + touch.contrast / 33 : 1 + touch.contrast / 110
  curve = curve.map((v) => {
    const bright = (Math.min(255, Math.max(0, v)) - 127.5) * steep + 127.5 + 1.2 * touch.light
    return touch.invert ? 255 - bright : bright
  })
  for (let at = 0; at < out.length; at++) if (at % 4 !== 3) out[at] = curve[out[at]!]!
  return out
}
