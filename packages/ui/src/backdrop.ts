import type { MouseEvent } from "react"

type Point = { clientX: number; clientY: number }
type Box = { top: number; right: number; bottom: number; left: number }

export function outside(box: Box, point: Point) {
  return point.clientX < box.left || point.clientX >= box.right ||
    point.clientY < box.top || point.clientY >= box.bottom
}

// Native dialogs retarget backdrop events to the dialog itself. A click
// there can also be a drag from inside, or a click on empty padding.
const pressed = new WeakSet<HTMLDialogElement>()
function backdrop(e: MouseEvent<HTMLDialogElement>) {
  return e.target === e.currentTarget && outside(e.currentTarget.getBoundingClientRect(), e)
}

export const dismissOnBackdrop = {
  onPointerDownCapture(e: MouseEvent<HTMLDialogElement>) {
    pressed.delete(e.currentTarget)
    if (e.button === 0 && backdrop(e)) pressed.add(e.currentTarget)
  },
  onPointerCancel(e: MouseEvent<HTMLDialogElement>) {
    pressed.delete(e.currentTarget)
  },
  onClick(e: MouseEvent<HTMLDialogElement>) {
    if (pressed.delete(e.currentTarget) && backdrop(e)) e.currentTarget.close()
  },
}
