// The desktop app's telnet spot port. The page decodes; the shell owns the port
// and only sends each confirmed station once every ten minutes.
import type { Spot } from "./types"
import { Coalescer } from "./click-guard.ts"

export type SpotFeedStatus = {
  listening: boolean
  address: string
  clients: number
  call: string
  sent: number
  error: string | null
  /** A logger sent SKIMMER/STOP; spots wait for SKIMMER/START. */
  stopped?: boolean
  passwordSet?: boolean
  /** FATHOM_TELNET fixes the address; the page can't move the port. */
  addressLocked?: boolean
}

/** The listener's telnet port, as /api/health reports it. Set with its flags. */
export type ListenerTelnet = { state: string; address: string; passwordSet?: boolean; stopped?: boolean; clients: number }

/** A logger's color for a call, from SKIMMER/STATUS: DUPE, NEWCTY, BNDCTY or NOTCFM. */
export type LoggerMark = { call: string; khz: number; code: string }
export type LoggerState = { stopped: boolean; marks: LoggerMark[] }

type Invoke = (command: string, args?: object) => Promise<unknown>

function invoker(): Invoke | null {
  const tauri = (globalThis as { __TAURI__?: { core?: { invoke?: Invoke } } }).__TAURI__
  return tauri?.core?.invoke ?? null
}

/** Only confirmed spots that are being heard now leave the page. The shell drops repeats. */
export function feedable(spots: Spot[]): Spot[] {
  return spots.filter((spot) => spot.confirmed && !spot.stale && spot.callsign.trim() !== "")
}

export async function publishSpots(spots: Spot[]): Promise<number> {
  const invoke = invoker()
  const ready = feedable(spots)
  if (!invoke || ready.length === 0) return 0
  try {
    return Number(await invoke("publish_spots", { spots: ready })) || 0
  } catch {
    return 0
  }
}

export async function readSpotFeed(): Promise<SpotFeedStatus | null> {
  const invoke = invoker()
  if (!invoke) return null
  try {
    return (await invoke("spot_status")) as SpotFeedStatus
  } catch {
    return null
  }
}

/** Pitch, sideband and dial map for SKIMMER/QSY from a logger, so it tunes like a click. */
export async function setSpotTune(tune: {
  pitchHz: number
  sideband: string
  dialReference: string
  transverterKhz?: number
  ppm?: number
}): Promise<void> {
  const invoke = invoker()
  if (!invoke) return
  try {
    await invoke("spot_set_tune", { tune })
  } catch {
    // An older shell without the command keeps the carrier dial.
  }
}

export async function saveSpotCall(call: string): Promise<SpotFeedStatus> {
  const invoke = invoker()
  if (!invoke) throw new Error("The spot port runs in the desktop app")
  return (await invoke("spot_set_call", { call })) as SpotFeedStatus
}

/**
 * Move the desktop port or change its password. `password` undefined keeps
 * the current one; "" removes it.
 */
export async function saveSpotPort(address: string, password?: string): Promise<SpotFeedStatus> {
  const invoke = invoker()
  if (!invoke) throw new Error("The spot port runs in the desktop app")
  return (await invoke("spot_set_port", { address, password: password ?? null })) as SpotFeedStatus
}

/** The address leaves this computer: other machines on the network can log in. */
export function isOpenAddress(address: string): boolean {
  const host = address.trim().replace(/:\d+$/, "").replace(/^\[|\]$/g, "")
  return host !== "" && host !== "127.0.0.1" && host !== "localhost" && host !== "::1"
}

export async function readListenerTelnet(token = ""): Promise<ListenerTelnet | null> {
  try {
    const headers: Record<string, string> = {}
    if (token) headers["x-api-token"] = token
    const response = await fetch("/api/health", { headers })
    if (!response.ok) return null
    const body = (await response.json()) as { telnet?: ListenerTelnet }
    return body.telnet ?? null
  } catch {
    return null
  }
}

export function describeFeed(status: SpotFeedStatus): string {
  if (status.error) return `Spot port off: ${status.error}`
  if (!status.listening) return "Spot port starting…"
  const who = status.clients === 1 ? "1 logger" : `${status.clients} loggers`
  const held = status.stopped ? " · held by the logger (SKIMMER/STOP)" : ""
  return `Telnet ${status.address} · ${who} connected · ${status.sent} sent${held}`
}

/**
 * The operator clicked a call. Loggers on the spot port get the skimmer
 * `Clicked on "CALL" at kHz` line and can put the call in their entry window.
 * The desktop app sends it from its own port; a page served by the listener
 * asks the listener. Returns false when neither is there.
 */
export function announceClick(call: string, khz: number, viaListener: boolean, token = ""): Promise<boolean> {
  // One line per click, even when a double-click reports three.
  return clicks.run(`${call}|${khz.toFixed(2)}`, () => sendClick(call, khz, viaListener, token))
}

const clicks = new Coalescer<boolean>()

async function sendClick(call: string, khz: number, viaListener: boolean, token: string): Promise<boolean> {
  const invoke = invoker()
  if (invoke) {
    try {
      await invoke("spot_click", { call, khz })
      return true
    } catch {
      return false
    }
  }
  if (!viaListener) return false
  try {
    const headers: Record<string, string> = { "content-type": "application/json" }
    if (token) headers["x-api-token"] = token
    const response = await fetch("/api/click", { method: "POST", headers, body: JSON.stringify({ call, khz }) })
    return response.ok
  } catch {
    return false
  }
}

/** What loggers set over the spot port, from the desktop app or the listener. */
export async function readLogger(viaListener: boolean, token = ""): Promise<LoggerState | null> {
  const invoke = invoker()
  try {
    if (invoke) return (await invoke("spot_logger")) as LoggerState
    if (!viaListener) return null
    const headers: Record<string, string> = {}
    if (token) headers["x-api-token"] = token
    const response = await fetch("/api/logger", { headers })
    return response.ok ? ((await response.json()) as LoggerState) : null
  } catch {
    return null
  }
}

export type LogEvent = { seq: number; kind: "add" | "delete"; call: string; band: string }
export type LogStatus = { listening: boolean; address: string; received: number; error: string | null; events: LogEvent[] }

/** Start (address) or stop (null) listening for a logger's UDP contact broadcasts. Desktop app only. */
export async function listenContactLog(address: string | null): Promise<LogStatus | null> {
  const invoke = invoker()
  if (!invoke) return null
  try {
    return (await invoke("log_listen", { address })) as LogStatus
  } catch {
    return null
  }
}

export async function pollContactLog(since: number): Promise<LogStatus | null> {
  const invoke = invoker()
  if (!invoke) return null
  try {
    return (await invoke("log_poll", { since })) as LogStatus
  } catch {
    return null
  }
}

/** The page's live decode counters, for SKIMMER/SETT. Kept by the desktop shell. */
export type DecodeStats = {
  heard: number
  shown: number
  chars: number
  unconfirmed: number
  levelDbfs: number | null
  squelchDb: number
}

export async function reportDecodeStats(stats: DecodeStats): Promise<void> {
  const invoke = invoker()
  if (!invoke) return
  try {
    await invoke("report_decode_stats", { stats })
  } catch {
    // An older shell has no counters.
  }
}

/** What Settings → Diagnostics shows: the shell's log and counters. */
export type ShellDiagnostics = {
  version: string
  os: string
  logFile: string | null
  log: string[]
  cat: { state: string; mode?: string | null; frequencyHz?: number | null; cwPitchHz?: number | null; error?: string | null; link?: string | null }
  rigctld: { state: string; pid?: number | null; restarts: number; error?: string | null; log: string[]; program?: string | null; version?: string | null }
  spots: { sent: number; repeats: number }
  clients: number
}

export async function readDiagnostics(): Promise<ShellDiagnostics | null> {
  const invoke = invoker()
  if (!invoke) return null
  try {
    return (await invoke("diagnostics")) as ShellDiagnostics
  } catch {
    return null
  }
}
