// Sharing the log with other field computers through a folder. The logbook
// does the exchange; this keeps the settings and words the result.

import type { ShareSetup, ShareView } from "./api.ts"

const SHARE_KEY = "fathomlogger.field.share"
/** Seconds between exchanges while sharing is on. */
export const SHARE_EVERY = 30

export type Share = {
  on: boolean
  folder: string | null
  label: string
  /** Made up once, so this computer keeps one file in the folder. */
  device: string
  /** UTC, `2026-12-17T12:00`. Contacts made earlier stay private. */
  since: string
}

const newDevice = () => [...crypto.getRandomValues(new Uint8Array(8))].map((b) => b.toString(16).padStart(2, "0")).join("")

export function readShare(store: Pick<Storage, "getItem" | "setItem">, now = new Date()): Share {
  let saved: Partial<Share> | null = null
  try {
    saved = JSON.parse(store.getItem(SHARE_KEY) ?? "null")
  } catch {
    // Start again below.
  }
  const text = (v: unknown) => (typeof v === "string" ? v : "")
  const known = /^[0-9a-f]{16}$/.test(text(saved?.device))
  const share: Share = {
    on: saved?.on === true,
    folder: text(saved?.folder) || null,
    label: text(saved?.label),
    device: known ? saved!.device! : newDevice(),
    since: /^\d{4}-\d\d-\d\dT\d\d:\d\d$/.test(text(saved?.since)) ? saved!.since! : `${now.toISOString().slice(0, 10)}T00:00`,
  }
  if (!known) saveShare(store, share)
  return share
}

export function saveShare(store: Pick<Storage, "setItem">, share: Share): void {
  store.setItem(SHARE_KEY, JSON.stringify(share))
}

/** Why sharing cannot be turned on yet, or null. */
export function shareProblem(share: Share, keyFile: string | null): string | null {
  if (!keyFile) return "Choose the activation key, or make one"
  if (!share.folder) return "Choose the shared folder"
  if (!/^[A-Za-z0-9 -]{1,24}$/.test(share.label.trim())) return "Name this computer with up to 24 letters, digits, spaces or dashes"
  return null
}

/** What the logbook needs, or null while something is missing. */
export function shareSetup(share: Share, keyFile: string | null): ShareSetup | null {
  if (shareProblem(share, keyFile)) return null
  return { keyFile: keyFile!, folder: share.folder!, label: share.label.trim(), device: share.device, since: share.since }
}

const contacts = (n: number) => `${n} ${n === 1 ? "contact" : "contacts"}`

/** Where the shared contacts are. A copy counts once another computer has shown that it holds it. */
export function copiesLine(view: ShareView): string {
  if (!view.shared) return "No contacts to share yet."
  if (!view.computers.length) return `${contacts(view.shared)} shared. No other computer has used this folder yet, so they are only here.`
  if (!view.onlyHere) return `${contacts(view.shared)} shared, each on at least two computers.`
  return `${contacts(view.shared)} shared. ${contacts(view.onlyHere)} ${view.onlyHere === 1 ? "is" : "are"} only on this computer until another one takes ${view.onlyHere === 1 ? "it" : "them"}.`
}

export function computerLine({ name, behind }: ShareView["computers"][number]): string {
  return behind ? `${name}: ${contacts(behind)} behind when it last wrote` : `${name}: has everything here`
}

/** What the last exchange means for the button in the top bar. */
export function shareBadge(on: boolean, view: ShareView | null, problem: string | null): string {
  if (!on) return ""
  if (problem) return "not reached"
  if (!view) return ""
  if (view.conflicts) return `${view.conflicts} to settle`
  return view.onlyHere ? `${view.onlyHere} only here` : "all copied"
}
