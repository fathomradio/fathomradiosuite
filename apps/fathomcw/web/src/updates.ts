import type { UpdateView } from "@fathom/ui"

import { tauriInvoke } from "./rig-client.ts"

type Listen = (event: string, hear: (event: { payload: UpdateView }) => void) => Promise<() => void>

/** Newer versions of the desktop app. The listener's page has none of this. */
function ask<T>(command: string, args?: object): Promise<T> {
  const invoke = tauriInvoke()
  if (!invoke) return Promise.reject(new Error("Only the desktop app looks for new versions."))
  return invoke(command, args) as Promise<T>
}

export const updates = {
  look: () => ask<UpdateView>("updates_look"),
  check: () => ask<UpdateView>("updates_check"),
  set: (on: boolean, test: boolean) => ask<UpdateView>("updates_set", { on, test }),
  skip: (version: string) => ask<UpdateView>("updates_skip", { version }),
  get: (version: string) => ask<UpdateView>("updates_get", { version }),
  install: (version: string) => ask<void>("updates_install", { version }),
  open: (page: string) => ask<void>("updates_open", { page }),
}

/** Hears of a version that the daily question found. */
export function onNewer(hear: (version: string) => void): () => void {
  const tauri = (globalThis as { __TAURI__?: { event?: { listen?: Listen } } }).__TAURI__
  let stop = () => {}
  let over = false
  void tauri?.event
    ?.listen?.("updates", ({ payload }) => payload.newer && hear(payload.newer.version))
    .then((off) => (over ? off() : (stop = off)))
    .catch(() => {})
  return () => {
    over = true
    stop()
  }
}
