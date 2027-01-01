// SPDX-License-Identifier: GPL-2.0-or-later
import { useEffect, useRef } from "react"

import { appKey } from "./app-key.ts"

const TYPING = 'textarea, select, [contenteditable="true"], input:not([type="checkbox"], [type="radio"], [type="range"], [type="button"], [type="file"])'

/** A field that takes letters has the focus. */
export const isTyping = (target: EventTarget | null) => target instanceof Element && target.closest(TYPING) !== null

/** Takes the keys while no window lies over the app. An open window has its own. */
export function useAppKeys(does: { help: () => void; settings: () => void }) {
  const now = useRef(does)
  now.current = does
  useEffect(() => {
    const pressed = (e: KeyboardEvent) => {
      const asked = appKey(e, isTyping(e.target))
      if (!asked || document.querySelector("dialog[open], [role=dialog]")) return
      e.preventDefault()
      now.current[asked]()
    }
    window.addEventListener("keydown", pressed)
    return () => window.removeEventListener("keydown", pressed)
  }, [])
}
