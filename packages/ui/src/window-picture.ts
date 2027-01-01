import { useEffect, useRef } from "react"

/** For an app's list of keys. */
export const PICTURE_KEYS = [["Ctrl+Shift+S", "Take a screenshot of the window: copies it, then asks where to save it"]] as const

/** Ctrl+Shift+S, or the Command key on a Mac. */
export function isPictureKey(e: Pick<KeyboardEvent, "key" | "ctrlKey" | "metaKey" | "shiftKey" | "altKey">): boolean {
  return (e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && e.key.toLowerCase() === "s"
}

/** A desktop window whose web view gives a picture of itself. Only Linux does so far. */
export function canPicture(where: { __TAURI_INTERNALS__?: unknown; navigator?: { userAgent: string } } = globalThis as never): boolean {
  return where.__TAURI_INTERNALS__ !== undefined && /Linux/.test(where.navigator?.userAgent ?? "")
}

export interface WindowPicture {
  /** The window as a PNG, from the app's shell. */
  take: () => Promise<Blob>
  /** Puts it on the clipboard. The usual one is the browser's. */
  copy?: (png: Promise<Blob>) => Promise<void>
  /** Asks where to save it and does. False when the operator chose nowhere. */
  save: (name: string, png: Blob) => Promise<boolean>
}

const toClipboard = (png: Promise<Blob>) => navigator.clipboard.write([new ClipboardItem({ "image/png": png })])

/** `fathomcw-2026-01-31-1405.png`, in UTC. */
export function pictureName(app: string, at: Date): string {
  const [day, time] = at.toISOString().split("T") as [string, string]
  return `${app}-${day}-${time.slice(0, 5).replace(":", "")}.png`
}

/**
 * Copy and save a picture of the window. Says what came of it. Throws only when
 * there was no picture or it could not be saved.
 */
export async function pictureWindow(app: string, { take, copy = toClipboard, save }: WindowPicture, at = new Date()): Promise<string> {
  const png = take()
  // A clipboard that takes no pictures does not keep it from being saved.
  const copied = await copy(png).then(() => true, () => false)
  const saved = await save(pictureName(app, at), await png)
  if (saved) return copied ? "Picture copied and saved" : "Picture saved. It could not be copied"
  return copied ? "Picture copied" : "The picture could not be copied"
}

/** Take a picture when the key is pressed. Pass null where [`canPicture`] is false. */
export function useWindowPicture(app: string, how: WindowPicture | null, said: (text: string) => void) {
  const now = useRef({ how, said })
  now.current = { how, said }
  const on = how !== null
  useEffect(() => {
    if (!on) return
    let busy = false
    const press = (e: KeyboardEvent) => {
      if (!isPictureKey(e)) return
      e.preventDefault()
      if (e.repeat || busy || !now.current.how) return
      busy = true
      pictureWindow(app, now.current.how).then((text) => now.current.said(text), (err) => now.current.said(`No picture: ${String(err)}`)).finally(() => {
        busy = false
      })
    }
    window.addEventListener("keydown", press)
    return () => window.removeEventListener("keydown", press)
  }, [app, on])
}
