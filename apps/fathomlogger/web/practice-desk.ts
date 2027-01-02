// A practice window: the real entry line and scoring, with made-up stations in
// place of the radio's station. The desktop app gives such a window its own
// throwaway folder and no connection to the station or a network. This part
// answers what the page asks of a station.

import type { Backend, ContestSetup, Profile } from "./api.ts"
import { COUNTRIES_KEY, HISTORY_KEY, SCP_KEY } from "./aids.ts"
import { NO_BUS, type BusView, type MessagePhase } from "./bus.ts"
import { CONTEST_KEY } from "./contest.ts"
import { MESSAGES_KEY } from "./messages.ts"
import { lasts, PRACTICE_START, PracticeBand, type Marked, type PracticeSettings, type PracticeWay } from "./practice.ts"
import { DIALS, garbled, kindOf, letterMs, PracticeScreen, practiceModes, type ScreenLine } from "./practice-modes.ts"
import { PracticeSound } from "./practice-sound.ts"

/** What a practice window takes over from the usual one. */
export type PracticeSeed = { profile: Profile | null; kept: Record<string, string>; /** The mode of the entry line, to start with when the contest counts it. */ mode?: string }

/** How the page looks, the messages, and where the call files are. Nothing that opens a connection. */
const KEPT = [
  MESSAGES_KEY, SCP_KEY, HISTORY_KEY, COUNTRIES_KEY,
  "fathomlogger.theme", "fathomlogger.units", "fathomlogger.clock", "fathomlogger.cqPause", "fathomlogger.cabrillo", "fathomlogger.edi", "fathomlogger.entry.tiles",
]

/** The contest is the one that is set up, with every contact of the practice in it. */
export function seedOf(profile: Profile | null, contest: ContestSetup | null, store: Pick<Storage, "getItem">, mode = ""): PracticeSeed {
  const kept: Record<string, string> = {}
  for (const key of KEPT) {
    const value = store.getItem(key)
    if (value !== null) kept[key] = value
  }
  const practised: ContestSetup = contest
    ? { ...contest, since: null, until: null, transmitter: null }
    : { id: "PRACTICE", points: 1, multiplier: "none", since: null, sentExchange: "#" }
  kept[CONTEST_KEY] = JSON.stringify(practised)
  return { profile, kept, mode }
}

/** A store that forgets everything with the window. */
export function memoryStore(kept: Record<string, string>): Storage {
  const map = new Map(Object.entries(kept))
  return {
    get length() {
      return map.size
    },
    clear: () => map.clear(),
    getItem: (key) => map.get(key) ?? null,
    key: (n) => [...map.keys()][n] ?? null,
    removeItem: (key) => void map.delete(key),
    setItem: (key, value) => void map.set(key, String(value)),
  }
}

/** The practice, as its bar on the page uses it. */
export type PracticeDesk = {
  settings(): PracticeSettings
  /** The modes of the contest that can be practised. */
  modes(): string[]
  /** What is printed now: in a text mode, and where no sound can be had. */
  screen(): ScreenLine[]
  /** Whether stations can be heard in this mode, and not only read. */
  heard(): boolean
  change(change: Partial<PracticeSettings>): void
  marked(): readonly Marked[]
  /** Called when a contact was checked. */
  onMarked(listen: () => void): () => void
}

const refused = async (): Promise<never> => {
  throw new Error("Not in a practice")
}

/** `real` with made-up stations in place of its station. */
export function practiceBackend(real: Backend, seed: PracticeSeed, now: () => number = () => performance.now(), sound: Pick<PracticeSound, "wake" | "level" | "play" | "hush" | "tune" | "heard" | "speaking"> = new PracticeSound()): Backend {
  const contest = JSON.parse(seed.kept[CONTEST_KEY] ?? "null") as ContestSetup | null
  const listeners = new Set<(bus: BusView) => void>()
  const watchers = new Set<() => void>()
  const modes = practiceModes(contest?.definition)
  const mode = modes.find((m) => m === seed.mode) ?? modes.find((m) => kindOf(m) === kindOf(seed.mode || "CW")) ?? modes[0] ?? "CW"
  const screen = new PracticeScreen()
  let bus: BusView = { ...NO_BUS, connected: true, messages: true, owner: "Practice", rig: { freqHz: DIALS[mode]!, mode, stale: false } }
  const say = (change: Partial<BusView>) => {
    bus = { ...bus, ...change }
    for (const listen of listeners) listen(bus)
  }
  const band = new PracticeBand({
    myCall: seed.profile?.call ?? "N0CALL",
    contest,
    settings: { ...PRACTICE_START, mode },
    sounding: () => sound.speaking(),
    hear(sounds) {
      sound.play(sounds)
      for (const { from, text, mode, speed, level, inMs } of sounds) {
        const mine = from === "me"
        const print = kindOf(mode) === "text"
        if (!print && sound.heard(mode)) continue
        // A weak station in much noise prints badly.
        const chance = mine || !print ? 0 : 0.35 * band.settings.noise ** 2 * (1 - level)
        screen.add({ mine, text: garbled(text, chance, Math.random), letterMs: print ? letterMs(mode, text) : lasts(mode, text, speed) / text.length, inMs }, now())
      }
    },
    told: (requestId, phase: MessagePhase, note = "", text) => say({ message: { requestId, phase, note, ...(text === undefined ? {} : { text }) } }),
  })
  sound.tune(mode)
  const counted = () => practiceModes(band.contest?.definition)
  let awake = false
  const turnTo = (next: string) => {
    band.turnTo(next, now())
    sound.hush()
    sound.tune(next)
    screen.clear()
  }
  const wake = () => {
    sound.wake(band.settings.noise)
    if (!awake) band.begin(band.settings.way, now())
    awake = true
  }
  if (typeof window !== "undefined") {
    window.addEventListener("keydown", wake, true)
    window.addEventListener("pointerdown", wake, true)
  }
  setInterval(() => band.tick(now()), 30)

  const practice: PracticeDesk = {
    settings: () => band.settings,
    // The contest may be changed in the practice too.
    modes: () => [...new Set([...counted(), band.settings.mode])],
    screen: () => screen.lines(now()),
    heard: () => sound.heard(band.settings.mode),
    change({ mode, ...change }) {
      if (mode && mode !== band.settings.mode) {
        turnTo(mode)
        say({ rig: { freqHz: DIALS[mode]!, mode, stale: false } })
      }
      const way: PracticeWay = change.way ?? band.settings.way
      const other = way !== band.settings.way
      band.settings = { ...band.settings, ...change }
      if (change.noise !== undefined) sound.level(change.noise)
      if (other) {
        band.stop()
        sound.hush()
        screen.clear()
        band.begin(way, now())
      }
    },
    marked: () => band.marked,
    onMarked(listen) {
      watchers.add(listen)
      return () => void watchers.delete(listen)
    },
  }
  return {
    ...real,
    practice,
    busView: async () => bus,
    async onBus(listen) {
      listeners.add(listen)
      return () => void listeners.delete(listen)
    },
    async sendMessage(kind, text, _label, wpm) {
      if (kind !== "cw") return { kind: "refused", problem: "a practice sends the text of the CW messages" }
      wake()
      return { kind: "sent", requestId: band.send(text, wpm, now()) }
    },
    changeMessage: async (id, text) => band.change(id, text, now()),
    async stopMessages(id) {
      if (id && bus.message?.requestId !== id) return false
      if (band.stop()) {
        sound.hush()
        screen.cut(now())
      }
      return true
    },
    async log(line, confirmDupe, setup) {
      const said = await real.log(line, confirmDupe, setup)
      if (said.kind === "saved") {
        band.logged(line)
        for (const tell of watchers) tell()
      }
      return said
    },
    contestSerial: async () => null,
    async contestScore(setup) {
      // It may be changed in the practice too.
      band.contest = setup
      return real.contestScore(setup)
    },
    async qsy(_, { freqHz, mode }) {
      const next = counted().find((m) => m === mode) ?? band.settings.mode
      if (next !== band.settings.mode) turnTo(next)
      say({ rig: { freqHz, mode: next, stale: false } })
      return "sent"
    },
    async tellContest() {},
    async setMarkers() {},
    async stationPicked() {},
    startPractice: refused,
    liveStart: refused,
    connectCluster: refused,
    armVox: refused,
    startPhoneSender: refused,
  }
}
