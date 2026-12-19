import { useLayoutEffect, type RefObject } from "react"

/**
 * Copies `value` into `ref.current` after each render, before any effect,
 * timer or event handler runs. Workers, listeners and timers read the ref for
 * the newest value without being set up again.
 */
export function useSyncRef<T>(ref: RefObject<T>, value: T): void {
  useLayoutEffect(() => {
    ref.current = value
  })
}

