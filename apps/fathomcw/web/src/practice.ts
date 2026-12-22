// Learning practice: the learner's progress and the on-screen key. The
// lessons and scores come from the decoder's WebAssembly package. Nothing
// here reaches a radio, the spot list or a log.

export const PRACTICE_KEY = "fathom.practice"
export const FIRST_LEVEL = 2
export const LAST_LEVEL = 42

export type LessonKind = "groups" | "words" | "calls" | "exchanges" | "message" | "own"
export type KeyKind = "straight" | "a" | "b"

export type PracticeSettings = {
  kind: LessonKind
  count: number
  /** Speed of each character. */
  charWpm: number
  /** Overall speed, never above charWpm. */
  overallWpm: number
  pitchHz: number
  key: KeyKind
  keyWpm: number
  /** Swap the paddles. */
  swap: boolean
}

export type Practice = PracticeSettings & {
  /** Course characters in use. */
  level: number
  lessons: number
  /** [sent, copied] for each character over all lessons. */
  totals: Record<string, [number, number]>
}

export type LessonScore = {
  accuracy: number
  sent: number
  copied: number
  missed: number
  extra: number
  characters: Record<string, [number, number]>
  confused: [string, string, number][]
  level: number
}

export const NEW_PRACTICE: Practice = {
  kind: "groups", count: 20, charWpm: 20, overallWpm: 10, pitchHz: 600,
  key: "b", keyWpm: 18, swap: false,
  level: FIRST_LEVEL, lessons: 0, totals: {},
}

export const LIMITS = {
  count: [1, 200], charWpm: [5, 60], overallWpm: [3, 60], pitchHz: [200, 1500], keyWpm: [5, 50],
  level: [FIRST_LEVEL, LAST_LEVEL],
} as const

const KINDS: readonly string[] = ["groups", "words", "calls", "exchanges", "message", "own"]

function within(value: unknown, [low, high]: readonly [number, number], fallback: number) {
  return typeof value === "number" && Number.isFinite(value) ? Math.min(high, Math.max(low, value)) : fallback
}

/** Saved practice, with anything damaged or out of range put right. */
export function readPractice(text: string | null): Practice {
  let raw: Record<string, unknown> = {}
  try {
    const parsed: unknown = JSON.parse(text ?? "{}")
    if (parsed && typeof parsed === "object") raw = parsed as Record<string, unknown>
  } catch {
    // Start over.
  }
  const d = NEW_PRACTICE
  const totals: Record<string, [number, number]> = {}
  if (raw.totals && typeof raw.totals === "object") {
    for (const [name, pair] of Object.entries(raw.totals)) {
      if (Array.isArray(pair) && pair.length === 2 && pair.every((n) => Number.isInteger(n) && n >= 0) && pair[1] <= pair[0]) {
        totals[name] = [pair[0], pair[1]]
      }
    }
  }
  const charWpm = within(raw.charWpm, LIMITS.charWpm, d.charWpm)
  return {
    kind: KINDS.includes(raw.kind as string) ? (raw.kind as LessonKind) : d.kind,
    count: Math.round(within(raw.count, LIMITS.count, d.count)),
    charWpm,
    overallWpm: Math.min(charWpm, within(raw.overallWpm, LIMITS.overallWpm, d.overallWpm)),
    pitchHz: within(raw.pitchHz, LIMITS.pitchHz, d.pitchHz),
    key: raw.key === "straight" || raw.key === "a" ? raw.key : d.key,
    keyWpm: within(raw.keyWpm, LIMITS.keyWpm, d.keyWpm),
    swap: raw.swap === true,
    level: Math.round(within(raw.level, LIMITS.level, d.level)),
    lessons: Math.round(within(raw.lessons, [0, 1e9], 0)),
    totals,
  }
}

/** Count one checked lesson. */
export function addLesson(practice: Practice, score: LessonScore): Practice {
  const totals = { ...practice.totals }
  for (const [name, [sent, copied]] of Object.entries(score.characters)) {
    const [s, c] = totals[name] ?? [0, 0]
    totals[name] = [s + sent, c + copied]
  }
  return { ...practice, level: score.level, lessons: practice.lessons + 1, totals }
}

/** The characters copied least often, worst first, with their share right. */
export function weakest(characters: Record<string, [number, number]>, count = 8): [string, number][] {
  return Object.entries(characters)
    .filter(([, [sent, copied]]) => copied < sent)
    .map(([name, [sent, copied]]): [string, number] => [name, copied / sent])
    .sort((a, b) => a[1] - b[1])
    .slice(0, count)
}

/** Which paddle or key a keyboard key works, or null. Both Ctrl keys are what most paddle adapters send. */
export function keyFor(code: string, kind: KeyKind, swap: boolean): "dit" | "dah" | "key" | null {
  if (kind === "straight") return ["Space", "ControlLeft", "ControlRight"].includes(code) ? "key" : null
  const left = code === "ControlLeft" || code === "BracketLeft"
  if (!left && code !== "ControlRight" && code !== "BracketRight") return null
  return left === swap ? "dah" : "dit"
}

/** Edges are heard this long after they are made, so a late timer cannot bend them. */
const PADDLE_DELAY_S = 0.02
const RAMP_S = 0.004

/** `PracticePaddles` in the WebAssembly package. */
export type Paddles = {
  paddle(nowUs: number, dah: boolean, down: boolean): Float64Array
  advance(nowUs: number): Float64Array
  free(): void
}

/** The on-screen key: presses in, sidetone and keying times out. */
export class PracticeKeyer {
  readonly edges: number[] = []
  private readonly started = performance.now()
  private readonly context = new AudioContext({ latencyHint: "interactive" })
  private readonly tone = this.context.createOscillator()
  private readonly gain = this.context.createGain()
  private readonly held = new Set<string>()
  private readonly paddles: Paddles | null
  private readonly onEdges: () => void
  private timer = 0

  /** `paddles` is null for a straight key. */
  constructor(pitchHz: number, paddles: Paddles | null, onEdges: () => void) {
    this.paddles = paddles
    this.onEdges = onEdges
    this.tone.frequency.value = pitchHz
    this.gain.gain.value = 0
    this.tone.connect(this.gain).connect(this.context.destination)
    this.tone.start()
    void this.context.resume()
    if (paddles) this.timer = window.setInterval(() => this.take(paddles.advance(this.us(performance.now()))), 5)
  }

  /** `at` is the event's own time, so a busy page does not bend the keying. */
  press(which: "dit" | "dah" | "key", down: boolean, at: number) {
    if (this.held.has(which) === down) return
    if (down) this.held.add(which)
    else this.held.delete(which)
    const now = this.us(at)
    if (this.paddles) {
      if (which !== "key") this.take(this.paddles.paddle(now, which === "dah", down))
    } else this.take([now, down ? 1 : 0])
  }

  /** Let go of everything, as when the window loses focus. */
  release() {
    for (const which of [...this.held]) this.press(which as "dit" | "dah" | "key", false, performance.now())
  }

  close() {
    window.clearInterval(this.timer)
    void this.context.close()
    this.paddles?.free()
  }

  private us(at: number) {
    return Math.max(0, Math.round((at - this.started) * 1000))
  }

  private take(edges: ArrayLike<number>) {
    if (edges.length === 0) return
    const late = (performance.now() - this.started) / 1000
    for (let i = 0; i < edges.length; i += 2) {
      const at = edges[i], down = edges[i + 1]
      this.edges.push(at, down)
      const delay = this.paddles ? at / 1e6 - late + PADDLE_DELAY_S : 0
      this.gain.gain.setTargetAtTime(down ? 0.4 : 0, this.context.currentTime + Math.max(0, delay), RAMP_S / 3)
    }
    this.onEdges()
  }
}
