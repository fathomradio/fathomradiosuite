// A made-up station, so the page can be tried in a browser. Nothing here
// listens or sends.

import type { Backend, Heard, Macros, Reading, Sending, Transfers } from "./api.ts"

const SIGNALS = [
  { hz: 820, level: 200, width: 31, text: "CQ CQ CQ de N0CALL N0CALL FN31 pse k\r\n" },
  { hz: 1240, level: 130, width: 31, text: "N0CALL de N0CALL test signal, not on the air\r\n" },
  { hz: 2210, level: 170, width: 170, text: "RYRYRY CQ TEST DE N0CALL N0CALL FN31 K\r\n" },
]

export function preview(): Backend {
  let hear: (heard: Heard) => void = () => {}
  let show: (view: Transfers) => void = () => {}
  let tell: (news: Sending) => void = () => {}
  let sending: ReturnType<typeof setTimeout> | undefined
  const macros: Macros = { station: { mycall: "N0CALL", mygrid: "FN31" }, texts: { CQ: "CQ CQ CQ de {mycall} {mycall} {mygrid} pse k", Answer: "{call} de {mycall} {mycall} k" } }
  let timer: ReturnType<typeof setInterval> | undefined
  let reading: Reading = { kind: "find_psk" }
  let at = 0
  const base = { broadcast: false, changed_ms: Date.now(), snr_db: 11, retries: 0, signature: null, held: false, saved_to: null }
  const view: Transfers = {
    call: null,
    problem: null,
    entries: [
      { ...base, number: 1, direction: "receive", peer: "K1ABC", name: "net-notes.txt", size: 1830, done: 1830, state: "verified", held: true },
      { ...base, number: 2, direction: "send", peer: "K1ABC", name: "park.adi", size: 12400, done: 5200, state: "stopped", why: "the link was lost", can_resume: true, retries: 3 },
    ],
  }
  const read = () => {
    for (const n of SIGNALS.keys()) hear({ type: "lost", id: n + 1 })
    const chosen = SIGNALS.map((s, n) => ({ ...s, id: n + 1, rtty: s.width > 100 })).filter((s) => {
      if (reading.kind === "find_psk") return !s.rtty
      if (reading.kind === "find_rtty") return s.rtty
      return reading.kind === "one" && Math.abs(s.hz - (reading.center_hz ?? 0)) < 60
    })
    for (const s of chosen)
      hear({ type: "signal", id: s.id, mode: s.rtty ? "rtty-45" : "psk31", center_hz: s.hz, width_hz: 2 * s.width, snr_db: reading.kind === "one" ? null : s.level / 12, reversed: false })
    return chosen
  }
  return {
    preview: true,
    soundDevices: async () => ({ inputs: [{ label: "Preview input", default: true }], outputs: [{ label: "Preview output", default: true }] }),
    async send(order) {
      tell({ type: "started", text: order.text, seconds: 4, through: "nothing, this is a preview" })
      sending = setTimeout(() => tell({ type: "ended", outcome: "sent", why: null, keyed: true }), 4000)
    },
    async stopSending() {
      clearTimeout(sending)
      tell({ type: "ended", outcome: "stopped", why: null, keyed: true })
    },
    async macros(change) {
      if (change?.op === "save") macros.texts[change.name] = change.text
      if (change?.op === "remove") delete macros.texts[change.name]
      if (change?.op === "station") macros.station[change.field] = change.value
      return structuredClone(macros)
    },
    async fillMacro(name, given) {
      return macros.texts[name]!.replace(/\{(\w+)\}/g, (_, field: string) => {
        const value = given[field] || macros.station[field]
        if (!value) throw `{${field}} has no value`
        return value
      })
    },
    async listen(_, as) {
      clearInterval(timer)
      reading = as
      hear({ type: "started", source: "made-up signals", rate_hz: 12000 })
      let last: Reading | null = null
      let chosen: ReturnType<typeof read> = []
      timer = setInterval(() => {
        if (last !== reading) [last, chosen] = [reading, read()]
        at += 1
        const levels = Array.from({ length: 1366 }, (_, bin) => {
          const hz = bin * 2.93
          const near = SIGNALS.reduce((top, s) => Math.max(top, s.level * Math.exp(-(((hz - s.hz) / s.width) ** 2))), 0)
          return Math.min(255, Math.round(near + 20 + 25 * Math.random()))
        })
        hear({ type: "line", levels, hz_per_bin: 2.93, db_min: -70, db_max: -10 })
        if (at % 3 === 0) hear({ type: "level", peak_db: -14 + Math.random(), clipped: false })
        for (const s of chosen) hear({ type: "text", id: s.id, text: s.text[at % s.text.length]!, at_ms: Date.now() })
      }, 83)
    },
    async readAs(as) {
      reading = as
    },
    async stopListening() {
      clearInterval(timer)
      hear({ type: "ended", why: null })
    },
    async transfers(ask) {
      if (ask.op === "modem") view.call = ask.addr ? "N0CALL" : null
      else if (ask.op === "remove") view.entries = view.entries.filter((e) => e.number !== ask.number)
      else throw "The preview has no modem"
      show({ ...view })
    },
    pickFile: async () => "/preview/log.adi",
    pickSave: async (name) => `/preview/${name}`,
    onHeard: async (to) => {
      hear = to
      return () => {}
    },
    onSending: async (to) => {
      tell = to
      return () => {}
    },
    onTransfers: async (to) => {
      show = to
      return () => {}
    },
  }
}
