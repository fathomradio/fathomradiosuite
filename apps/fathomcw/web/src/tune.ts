import { tune_rf_hz, tune_spot_khz } from "./pkg/fathom_wasm.js"
import type { Analysis } from "./types"
import { apiToken } from "./api-token.ts"
import { airHz, NO_MAP, radioHz, type DialMap } from "./dial-map.ts"
import { Coalescer } from "./click-guard.ts"

export type TuneSettings = {
  pitchHz: number
  sideband: string
  dialReference: string
  iq: boolean
}

export function rfHz(dialHz: number, offsetHz: number, tune: TuneSettings) {
  return tune_rf_hz(dialHz, offsetHz, tune.pitchHz, tune.sideband, tune.dialReference, tune.iq) as number
}

export function spotKhz(dialHz: number, offsetHz: number, tune: TuneSettings) {
  return tune_spot_khz(dialHz, offsetHz, tune.pitchHz, tune.sideband, tune.dialReference, tune.iq) as number
}

/**
 * I/Q spectra start near minus half the sample rate. The live waterfall's
 * audio starts half an FFT bin below 0 Hz, the lower edge of its first bin.
 */
export function recordingIsIq(analysis: Analysis | null) {
  const spec = analysis?.spectrogram
  return spec !== undefined && spec.freqMinHz < -spec.binHz
}

type QsyReply = { ok?: boolean; reason?: string; frequencyHz?: number; mode?: string | null }

/** Whether this page was served by a listener, and whether it answers now. */
export type ListenerLink = "none" | "online" | "offline"
let listenerLink: ListenerLink = "none"

export function setListenerLink(link: ListenerLink) {
  listenerLink = link
}

export const LISTENER_OFFLINE = "The listener is offline, so the radio did not move. FathomCW is reconnecting."
const LISTENER_UNREACHABLE = "Could not reach the listener, so the radio did not move."

const qsys = new Coalescer<string>()

/**
 * Tune the radio so `rfHzValue` (on the air) sits at the pitch. `map` is the
 * desktop app's transverter offset and calibration: the listener reads its
 * radio's dial as is, so only the desktop path goes through it.
 */
export function tuneRadio(rfHzValue: number, khz: number, tune: TuneSettings, map: DialMap = NO_MAP): Promise<string> {
  // A double-click, or the same band button pressed twice, asks for one QSY.
  const key = ["rf", Math.round(rfHzValue), tune.pitchHz, tune.sideband, tune.dialReference, map.transverterKhz, map.ppm].join("|")
  return qsys.run(key, () => sendQsy({ rfHz: rfHzValue }, khz, tune, map))
}

/**
 * Set the radio's dial to `dialKhz` as is, in whatever mode the radio is in.
 * Band buttons use this: a band memory is a dial, not a station.
 */
export function tuneDial(dialKhz: number, tune: TuneSettings, map: DialMap = NO_MAP): Promise<string> {
  const dialHz = Math.round(dialKhz * 1000)
  const key = ["dial", dialHz, map.transverterKhz, map.ppm].join("|")
  return qsys.run(key, () => sendQsy({ dialHz }, dialKhz, tune, map))
}

type QsyTarget = { rfHz: number } | { dialHz: number }

async function sendQsy(target: QsyTarget, khz: number, tune: TuneSettings, map: DialMap): Promise<string> {
  if (listenerLink === "offline") return LISTENER_OFFLINE
  const settings = {
    pitchHz: tune.pitchHz,
    sideband: tune.sideband,
    dialReference: tune.dialReference,
  }
  const fromApi = await askListener({ ...target, ...settings })
  if (fromApi === "no-radio") {
    const forRadio = "rfHz" in target ? { rfHz: radioHz(target.rfHz, map) } : { dialHz: radioHz(target.dialHz, map) }
    const fromShell = await askShell({ ...forRadio, ...settings }, map)
    if (fromShell) return fromShell
    return copyFrequency(khz)
  }
  return fromApi
}

export { apiToken }

function authHeaders(json: boolean): HeadersInit {
  const headers: Record<string, string> = {}
  if (json) headers["content-type"] = "application/json"
  const token = apiToken()
  if (token) headers["x-api-token"] = token
  return headers
}

async function askListener(payload: object): Promise<string | "no-radio"> {
  try {
    const response = await fetch("/api/rig/qsy", {
      method: "POST",
      headers: authHeaders(true),
      body: JSON.stringify(payload),
      // A move to another band reads the radio's mode for up to a second.
      signal: AbortSignal.timeout(3000),
    })
    if (response.status === 401) return "This listener wants an API token. Set fathom.apiToken in local storage."
    const type = response.headers.get("content-type") ?? ""
    if (!response.ok || !type.includes("json")) return "no-radio"
    const body = (await response.json()) as QsyReply
    if (body.ok) return tuned(body.frequencyHz, body.mode)
    if (body.reason && body.reason !== "No radio connected") return body.reason
    return "no-radio"
  } catch {
    // A page from a listener that stopped answering is not "no radio".
    return listenerLink === "online" ? LISTENER_UNREACHABLE : "no-radio"
  }
}

async function askShell(payload: object, map: DialMap): Promise<string | null> {
  const tauri = (globalThis as { __TAURI__?: { core?: { invoke?: (cmd: string, args: object) => Promise<QsyReply> } } }).__TAURI__
  if (!tauri?.core?.invoke) return null
  try {
    const body = await tauri.core.invoke("tune_qsy", { body: payload })
    if (body?.ok) return tuned(body.frequencyHz === undefined ? undefined : airHz(body.frequencyHz, map), body.mode)
    return body?.reason ?? "No radio connected"
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err)
    if (/no radio/i.test(message)) return null
    return message
  }
}

/** Modes a CW station is copied in without a note. */
const CW_MODES = new Set(["CW", "CWR", "CW-R"])

export function tuned(frequencyHz: number | undefined, mode?: string | null) {
  const dial = (frequencyHz ?? 0) / 1000
  const text = `Tuned the radio. Dial is now ${dial.toFixed(3)} kHz.`
  const shown = mode?.trim().toUpperCase()
  if (!shown || CW_MODES.has(shown)) return text
  return `${text} The radio is in ${shown}.`
}

async function copyFrequency(khz: number) {
  const text = khz.toFixed(1)
  try {
    await Promise.race([
      navigator.clipboard.writeText(text),
      new Promise((_, reject) => setTimeout(() => reject(new Error("clipboard")), 400)),
    ])
    return `No radio connected. Copied ${text} kHz.`
  } catch {
    return `No radio connected. Frequency is ${text} kHz.`
  }
}

export async function publishTune(tune: TuneSettings) {
  try {
    const response = await fetch("/api/tune", {
      method: "POST",
      headers: authHeaders(true),
      body: JSON.stringify({
        pitchHz: tune.pitchHz,
        sideband: tune.sideband,
        dialReference: tune.dialReference,
      }),
    })
    if (!response.ok) return
    const type = response.headers.get("content-type") ?? ""
    if (!type.includes("json")) return
  } catch {
    // The page is open without the listener.
  }
}
