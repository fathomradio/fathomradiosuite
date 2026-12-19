// What the page can ask the logbook. In the window every call goes to the
// Rust shell, which answers through the logbook thread. Opened in a plain
// browser (the dev server or the UI tests) the page uses a preview log that
// lives in memory and says so on screen.

import type { EntryFields } from "./entry.ts"

export type Problem = { field: string; message: string }

export type Row = {
  id: number
  date: string
  time: string
  call: string
  band: string
  mode: string
  mhz: string
  rstSent: string
  rstRcvd: string
  exchangeSent: string
  exchangeRcvd: string
  theirRef: string
  myRef: string
  comment: string
}

export type Check = { band: string | null; dupe: Row | null; problems: Problem[]; ready: boolean }

export type Logged =
  | { kind: "saved"; row: Row }
  | { kind: "dupe"; of: Row }
  | { kind: "refused"; problem: Problem }

export type Profile = { call: string; grid: string | null; powerW: number | null; activity: string | null }
export type Info = { path: string; profile: Profile | null }

export interface Backend {
  /** True for the in-memory preview, which stores nothing. */
  preview: boolean
  info(): Promise<Info>
  check(line: EntryFields): Promise<Check>
  log(line: EntryFields, confirmDupe: boolean): Promise<Logged>
  search(query: string, limit?: number): Promise<Row[]>
  importAdif(): Promise<string | null>
  exportAdif(): Promise<string | null>
}

type TauriWindow = { __TAURI_INTERNALS__?: unknown }

export async function connect(): Promise<Backend> {
  if ((window as TauriWindow).__TAURI_INTERNALS__) return tauriBackend()
  const { previewBackend } = await import("./preview.ts")
  return previewBackend()
}

async function tauriBackend(): Promise<Backend> {
  const { invoke } = await import("@tauri-apps/api/core")
  const dialog = await import("@tauri-apps/plugin-dialog")
  const adif = [{ name: "ADIF", extensions: ["adi", "adif"] }]
  return {
    preview: false,
    info: () => invoke("logbook_info"),
    check: (line) => invoke("check_entry", { line }),
    log: (line, confirmDupe) => invoke("log_entry", { line, confirmDupe }),
    search: (query, limit) => invoke("search_log", { query, limit }),
    async importAdif() {
      const path = await dialog.open({ multiple: false, directory: false, filters: adif })
      return typeof path === "string" ? invoke("import_adif", { path }) : null
    },
    async exportAdif() {
      const path = await dialog.save({ defaultPath: "fathomlogger.adi", filters: adif })
      return path ? invoke("export_adif", { path }) : null
    },
  }
}
