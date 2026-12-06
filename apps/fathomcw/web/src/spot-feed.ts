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

/** Pitch and sideband for SKIMMER/QSY from a logger, so it tunes like a click. */
export async function setSpotTune(tune: { pitchHz: number; sideband: string; dialReference: string }): Promise<void> {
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
