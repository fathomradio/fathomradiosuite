// SPDX-License-Identifier: GPL-2.0-or-later

type Pressed = { key: string; ctrlKey: boolean; metaKey: boolean; altKey: boolean; defaultPrevented: boolean; isComposing: boolean }

/** What the keys of every app ask for: `?` for the shortcuts, `S` for Settings. */
export function appKey(e: Pressed, typing: boolean): "help" | "settings" | null {
  if (e.defaultPrevented || e.isComposing || typing || e.ctrlKey || e.metaKey || e.altKey) return null
  if (e.key === "?") return "help"
  return e.key.toLowerCase() === "s" ? "settings" : null
}
