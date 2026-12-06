// The desktop app's telnet spot port. The page decodes; the shell owns the port
// and only sends each confirmed station once every ten minutes.
import type { Spot } from "./types"

export type SpotFeedStatus = {
  listening: boolean
  address: string
  clients: number
  call: string
  sent: number
  error: string | null
}

type Invoke = (command: string, args?: object) => Promise<unknown>

function invoker(): Invoke | null {
  const tauri = (globalThis as { __TAURI__?: { core?: { invoke?: Invoke } } }).__TAURI__
  return tauri?.core?.invoke ?? null
}

/** Only confirmed spots leave the page. The shell drops repeats. */
export function feedable(spots: Spot[]): Spot[] {
  return spots.filter((spot) => spot.confirmed && spot.callsign.trim() !== "")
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

export function describeFeed(status: SpotFeedStatus): string {
  if (status.error) return `Spot port off: ${status.error}`
  if (!status.listening) return "Spot port starting…"
  const who = status.clients === 1 ? "1 logger" : `${status.clients} loggers`
  return `Telnet ${status.address} · ${who} connected · ${status.sent} sent`
}

/**
 * The operator clicked a call. Loggers on the spot port get CW Skimmer's
 * `Clicked on "CALL" at kHz` line and can put the call in their entry window.
 * The desktop app sends it from its own port; a page served by the listener
 * asks the listener. Returns false when neither is there.
 */
export async function announceClick(call: string, khz: number, viaListener: boolean, token = ""): Promise<boolean> {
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

export type LogEvent = { seq: number; kind: "add" | "delete"; call: string; band: string }
export type LogStatus = { listening: boolean; address: string; received: number; error: string | null; events: LogEvent[] }

/** Start (address) or stop (null) listening for N1MM+ contact broadcasts. Desktop app only. */
export async function listenN1mm(address: string | null): Promise<LogStatus | null> {
  const invoke = invoker()
  if (!invoke) return null
  try {
    return (await invoke("log_listen", { address })) as LogStatus
  } catch {
    return null
  }
}

export async function pollN1mm(since: number): Promise<LogStatus | null> {
  const invoke = invoker()
  if (!invoke) return null
  try {
    return (await invoke("log_poll", { since })) as LogStatus
  } catch {
    return null
  }
}
