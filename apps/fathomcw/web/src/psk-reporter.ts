// PSK Reporter uploads. Off unless the operator turns them on: when on, the
// desktop app (or the listener) sends the confirmed calls it hears, their
// frequency and SNR, with your call, grid and antenna, to pskreporter.info.
// The browser never talks to PSK Reporter itself.

import { apiToken } from "./api-token.ts"

export type PskStatus = {
  enabled: boolean
  call: string
  grid: string
  queued: number
  reportsSent: number
  datagramsSent: number
  lastSentUnix: number | null
  error: string | null
}

export type PskSettings = { enabled: boolean; grid: string; antenna: string }

export type PskReply = { status: PskStatus | null; error: string | null }

type Invoke = (command: string, args?: object) => Promise<unknown>

function invoker(): Invoke | null {
  const tauri = (globalThis as { __TAURI__?: { core?: { invoke?: Invoke } } }).__TAURI__
  return tauri?.core?.invoke ?? null
}

/** `fn42HN` → `FN42hn`, or null when it is not a 4- or 6-character Maidenhead square. */
export function normalizeGrid(text: string): string | null {
  const grid = text.trim()
  if (!/^[A-Ra-r]{2}[0-9]{2}([A-Xa-x]{2})?$/.test(grid)) return null
  return grid.slice(0, 2).toUpperCase() + grid.slice(2, 4) + grid.slice(4).toLowerCase()
}

/** Why it cannot be turned on yet, or null. */
export function pskBlocker(call: string, grid: string): string | null {
  const c = call.trim().toUpperCase()
  if (!c || c === "N0CALL") return "Set your callsign first (Logger feed above)."
  if (!normalizeGrid(grid)) return "Enter your grid square, like FN42 or FN42hn."
  return null
}

export function describePsk(status: PskStatus | null, nowUnix = Date.now() / 1000): string {
  if (!status || !status.enabled) return "Off. Nothing is sent."
  if (status.error) return `On, but the last upload failed: ${status.error}`
  const who = `On as ${status.call} in ${status.grid}`
  if (!status.lastSentUnix) {
    return status.queued ? `${who} · ${status.queued} waiting for the next upload (every 5 minutes)` : `${who} · waiting for confirmed spots`
  }
  const minutes = Math.max(0, Math.round((nowUnix - status.lastSentUnix) / 60))
  const ago = minutes === 0 ? "just now" : `${minutes} min ago`
  return `${who} · ${status.reportsSent} sent · last upload ${ago}${status.queued ? ` · ${status.queued} waiting` : ""}`
}

/** Desktop app: on, off, or new grid. Listener: the same through its API. */
export async function configurePsk(settings: PskSettings, listener: boolean): Promise<PskReply> {
  const grid = normalizeGrid(settings.grid) ?? settings.grid.trim()
  if (listener) {
    try {
      const headers: Record<string, string> = { "content-type": "application/json" }
      const token = apiToken()
      if (token) headers["x-api-token"] = token
      const response = await fetch("/api/listener", {
        method: "POST",
        headers,
        body: JSON.stringify({ pskReporter: settings.enabled, pskGrid: grid, pskAntenna: settings.antenna.trim() }),
      })
      const body = (await response.json()) as { ok?: boolean; reason?: string | null; pskReporter?: PskStatus }
      return { status: body.pskReporter ?? null, error: body.ok === false ? body.reason ?? "The listener refused." : null }
    } catch {
      return { status: null, error: "Could not reach the listener." }
    }
  }
  const invoke = invoker()
  if (!invoke) return { status: null, error: settings.enabled ? "PSK Reporter runs in the desktop app or on the listener." : null }
  try {
    const status = (await invoke("psk_configure", {
      request: { enabled: settings.enabled, grid, antenna: settings.antenna.trim() },
    })) as PskStatus
    return { status, error: null }
  } catch (err) {
    return { status: null, error: err instanceof Error ? err.message : String(err) }
  }
}

export async function readPsk(listener: boolean): Promise<PskStatus | null> {
  try {
    if (listener) {
      const response = await fetch("/api/health")
      const body = (await response.json()) as { pskReporter?: PskStatus }
      return body.pskReporter ?? null
    }
    const invoke = invoker()
    if (!invoke) return null
    return (await invoke("psk_status")) as PskStatus
  } catch {
    return null
  }
}

export const PSK_KEY = "fathom.psk"
export const DEFAULT_PSK: PskSettings = { enabled: false, grid: "", antenna: "" }

/** Saved on this computer only, and never restored from a backup, so it can't switch itself on. */
export function readPskSettings(raw: string | null): PskSettings {
  if (!raw) return { ...DEFAULT_PSK }
  try {
    const parsed = JSON.parse(raw) as Partial<PskSettings>
    return {
      enabled: parsed.enabled === true,
      grid: typeof parsed.grid === "string" ? parsed.grid.slice(0, 6) : "",
      antenna: typeof parsed.antenna === "string" ? parsed.antenna.slice(0, 64) : "",
    }
  } catch {
    return { ...DEFAULT_PSK }
  }
}
