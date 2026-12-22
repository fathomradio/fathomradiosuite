// Hand one station the operator picked to FathomLogger, which opens it for
// review. The desktop shell or the listener passes it to the station service
// on its own computer. Nothing is logged here.
import { apiToken } from "./api-token.ts"

export type Pick = { call: string; rfHz: number; heardMs: number; copy: string }

type Invoke = (command: string, args: object) => Promise<unknown>

/** What happened, for the status line. */
export async function sendPick(pick: Pick, listener: boolean): Promise<string> {
  const done = `Sent ${pick.call} to FathomLogger. Review it there before logging.`
  const tauri = (globalThis as { __TAURI__?: { core?: { invoke?: Invoke } } }).__TAURI__
  try {
    if (tauri?.core?.invoke) {
      await tauri.core.invoke("send_pick", { pick })
      return done
    }
    if (!listener) return "FathomLogger can be reached only from the desktop app or a listener's page."
    const headers: Record<string, string> = { "content-type": "application/json" }
    const token = apiToken()
    if (token) headers["x-api-token"] = token
    const response = await fetch("/api/pick", { method: "POST", headers, body: JSON.stringify(pick), signal: AbortSignal.timeout(6000) })
    if (response.status === 401) return "This listener wants an API token. Set fathom.apiToken in local storage."
    if (!response.ok) return "This listener cannot send to FathomLogger. Update it."
    const body = (await response.json()) as { ok?: boolean; reason?: string }
    return body.ok ? done : (body.reason ?? "The listener could not send it.")
  } catch (err) {
    return typeof err === "string" ? err : "Could not send it to FathomLogger."
  }
}
