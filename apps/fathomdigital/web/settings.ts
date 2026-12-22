// What the page keeps between visits, on this device only.

import type { Reading, Source } from "./api.ts"

export type Settings = {
  source: "device" | "stream" | "test"
  /** Null is the default device. */
  device: string | null
  stream: string
  /** `find_psk`, `find_rtty`, or a catalog mode. */
  mode: string
  centerHz: number
  reverse: boolean
  running: boolean
  theme: string
  palette: string
  topHz: number
  modem: string
  /** Stay connected to the modem for files. */
  files: boolean
}

export const DEFAULTS: Settings = {
  source: "device", device: null, stream: "127.0.0.1:7312", mode: "find_psk", centerHz: 1000, reverse: false, running: false,
  theme: "system", palette: "ocean", topHz: 3000, modem: "127.0.0.1:8303", files: false,
}

/** The modes the receiver has, by family. */
export const MODES: { label: string; modes: { id: string; name: string }[] }[] = [
  { label: "Every signal", modes: [{ id: "find_psk", name: "Find PSK" }, { id: "find_rtty", name: "Find RTTY" }] },
  {
    label: "One signal",
    modes: [["psk31", "PSK31"], ["psk63", "PSK63"], ["psk125", "PSK125"], ["psk250", "PSK250"], ["psk500", "PSK500"],
      ["qpsk31", "QPSK31"], ["qpsk63", "QPSK63"], ["qpsk125", "QPSK125"], ["qpsk250", "QPSK250"], ["qpsk500", "QPSK500"],
      ["rtty-45", "RTTY 45"], ["rtty-50", "RTTY 50"], ["rtty-75", "RTTY 75"]].map(([id, name]) => ({ id: id!, name: name! })),
  },
  { label: "Packet", modes: [{ id: "packet-1200", name: "Packet 1200" }, { id: "packet-300", name: "Packet 300 (HF)" }] },
]

const KEY = "fathom.digital.settings"
const LOCAL = /^(127\.0\.0\.1|localhost|\[::1\]):\d{1,5}$/

export const isLocal = (addr: string) => LOCAL.test(addr) && Number(addr.split(":").at(-1)) < 65536

export function parseSettings(raw: string | null): Settings {
  let v: Partial<Record<keyof Settings, unknown>> = {}
  try {
    const read: unknown = JSON.parse(raw ?? "{}")
    if (read && typeof read === "object") v = read
  } catch { /* unreadable settings are the defaults */ }
  const text = (key: "theme" | "palette", other: string) => (typeof v[key] === "string" ? (v[key] as string).slice(0, 64) : other)
  const addr = (key: "stream" | "modem") => (typeof v[key] === "string" && isLocal(v[key] as string) ? (v[key] as string) : DEFAULTS[key])
  return {
    source: v.source === "stream" || v.source === "test" ? v.source : "device",
    device: typeof v.device === "string" ? v.device : null,
    stream: addr("stream"),
    mode: MODES.some((f) => f.modes.some((m) => m.id === v.mode)) ? (v.mode as string) : DEFAULTS.mode,
    centerHz: typeof v.centerHz === "number" && v.centerHz >= 100 && v.centerHz <= 3900 ? v.centerHz : DEFAULTS.centerHz,
    reverse: v.reverse === true,
    running: v.running === true,
    theme: text("theme", DEFAULTS.theme),
    palette: text("palette", DEFAULTS.palette),
    topHz: v.topHz === 4000 ? 4000 : 3000,
    modem: addr("modem"),
    files: v.files === true,
  }
}

export const readSettings = () => parseSettings(localStorage.getItem(KEY))
export const saveSettings = (settings: Settings) => localStorage.setItem(KEY, JSON.stringify(settings))

export function sourceOf(s: Settings): Source {
  if (s.source === "test") return { kind: "test" }
  // `localhost` is for people. The receiver wants an address.
  if (s.source === "stream") return { kind: "stream", addr: s.stream.replace("localhost", "127.0.0.1") }
  return { kind: "device", name: s.device }
}

export const isOne = (mode: string) => MODES[1]!.modes.some((m) => m.id === mode)

export function readingOf(s: Settings): Reading {
  if (s.mode === "find_psk" || s.mode === "find_rtty") return { kind: s.mode }
  if (s.mode.startsWith("packet")) return { kind: "packet", mode: s.mode }
  return { kind: "one", mode: s.mode, center_hz: s.centerHz, shift_hz: null, reverse: s.reverse }
}
