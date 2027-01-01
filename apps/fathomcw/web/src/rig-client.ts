// CAT state shared by the page: read the radio, and the shell's invoke.
// Kept apart from radio.tsx so that file only exports its component.
import { apiToken } from "./tune"

export type RigSnapshot = {
  state: string
  frequencyHz?: number | null
  mode?: string | null
  /** The radio's CW pitch in hertz, when CAT can read it (desktop app). */
  cwPitchHz?: number | null
  /** Set when the mode has no sideband rule and spots assume USB. */
  modeNote?: string | null
  band?: string
  error?: string | null
  link?: string | null
  ok?: boolean
  reason?: string
  detail?: string
  overridden?: boolean
}

export type Invoke = (command: string, args?: object) => Promise<unknown>

export function tauriInvoke(): Invoke | null {
  const tauri = (globalThis as { __TAURI__?: { core?: { invoke?: Invoke } } }).__TAURI__
  return tauri?.core?.invoke ?? null
}

export function hasTauri() {
  return tauriInvoke() !== null
}

export function authHeaders(): HeadersInit {
  const headers: Record<string, string> = { "content-type": "application/json" }
  const token = apiToken()
  if (token) headers["x-api-token"] = token
  return headers
}

export async function readRig(): Promise<RigSnapshot | null> {
  try {
    const response = await fetch("/api/rig")
    const type = response.headers.get("content-type") ?? ""
    if (response.ok && type.includes("json")) {
      const body = (await response.json()) as RigSnapshot
      if (body.state) return body
    }
  } catch {
    // The desktop window has no listener. Ask the shell.
  }
  const invoke = tauriInvoke()
  if (!invoke) return null
  try {
    return (await invoke("cat_status")) as RigSnapshot
  } catch {
    return null
  }
}

export function rigLabel(rig: RigSnapshot | null) {
  if (!rig || rig.state === "off") return "No radio"
  if (rig.state === "connected") return "Radio connected"
  if (rig.state === "unknown") return "Radio unknown"
  return "Radio not responding"
}
