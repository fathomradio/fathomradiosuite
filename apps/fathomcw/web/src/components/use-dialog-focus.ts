import { useEffect, type RefObject } from "react"

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])'

/**
 * Modal focus for a dialog: move focus into it when it opens, keep Tab and
 * Shift+Tab inside it, and give focus back to whatever had it on close.
 */
export function useDialogFocus(open: boolean, ref: RefObject<HTMLElement | null>) {
  useEffect(() => {
    if (!open) return
    const before = document.activeElement instanceof HTMLElement ? document.activeElement : null
    const box = ref.current
    const items = () => (box ? Array.from(box.querySelectorAll<HTMLElement>(FOCUSABLE)).filter((el) => el.offsetParent !== null || el === document.activeElement) : [])
    const first = items()[0]
    if (first) first.focus()
    else box?.focus()
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Tab" || !box) return
      const list = items()
      if (!list.length) {
        event.preventDefault()
        return
      }
      const head = list[0]
      const tail = list[list.length - 1]
      const at = document.activeElement
      if (event.shiftKey && (at === head || !box.contains(at))) {
        event.preventDefault()
        tail.focus()
      } else if (!event.shiftKey && (at === tail || !box.contains(at))) {
        event.preventDefault()
        head.focus()
      }
    }
    document.addEventListener("keydown", onKey, true)
    return () => {
      document.removeEventListener("keydown", onKey, true)
      if (before && before.isConnected) before.focus()
    }
  }, [open, ref])
}
