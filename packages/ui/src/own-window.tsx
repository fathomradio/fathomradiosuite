import { useEffect, useRef, useState, type ReactNode } from "react"
import { createPortal } from "react-dom"

import { Button } from "./button"
import type { Box } from "./panels.ts"

type Props = {
  title: string
  /** Where it was on the screen. */
  box: Box | null
  /** It was moved or changed in size. */
  onBox: (box: Box) => void
  /** The operator closed it. */
  onClose: () => void
  children: ReactNode
}

/** The look of this page, also when the theme changes later. */
function dress(from: Document, to: Document): () => void {
  const styles = () => {
    to.head.querySelectorAll("[data-from-main]").forEach((old) => old.remove())
    for (const node of from.querySelectorAll<HTMLElement>('style, link[rel="stylesheet"]')) {
      const copy = to.importNode(node, true)
      if (node instanceof HTMLLinkElement) (copy as HTMLLinkElement).href = node.href
      copy.dataset.fromMain = ""
      to.head.append(copy)
    }
  }
  const attributes = () => {
    for (const [a, b] of [[from.documentElement, to.documentElement], [from.body, to.body]] as const) {
      for (const { name } of [...b.attributes]) if (!a.hasAttribute(name)) b.removeAttribute(name)
      for (const { name, value } of a.attributes) b.setAttribute(name, value)
    }
  }
  styles()
  attributes()
  const looks = new MutationObserver(attributes)
  looks.observe(from.documentElement, { attributes: true })
  looks.observe(from.body, { attributes: true })
  const sheets = new MutationObserver(styles)
  sheets.observe(from.head, { childList: true })
  return () => {
    looks.disconnect()
    sheets.disconnect()
  }
}

const typed = (target: EventTarget | null) => {
  const at = target as Partial<HTMLElement> | null
  return at?.isContentEditable === true || /^(INPUT|TEXTAREA|SELECT)$/.test(at?.tagName ?? "")
}

/**
 * The keys that the app takes everywhere, and above all Escape to stop, work
 * from this window too. What is typed into a field stays there. When the
 * window loses the keyboard the page hears that as well, so that nothing goes
 * on for a key whose release nobody saw.
 */
function passKeys(own: Window): () => void {
  const key = (e: KeyboardEvent) => {
    if (e.defaultPrevented || (typed(e.target) && e.key !== "Escape")) return
    const again = new KeyboardEvent(e.type, {
      key: e.key, code: e.code, location: e.location, repeat: e.repeat, isComposing: e.isComposing,
      ctrlKey: e.ctrlKey, shiftKey: e.shiftKey, altKey: e.altKey, metaKey: e.metaKey, bubbles: true, cancelable: true,
    })
    if (!document.body.dispatchEvent(again)) e.preventDefault()
  }
  const away = () => void window.dispatchEvent(new Event("blur"))
  own.addEventListener("keydown", key)
  own.addEventListener("keyup", key)
  own.addEventListener("blur", away)
  return () => {
    own.removeEventListener("keydown", key)
    own.removeEventListener("keyup", key)
    own.removeEventListener("blur", away)
    away()
  }
}

type Now = Pick<Props, "box" | "onBox" | "onClose">

/** Make the window ready, watch it, and return what ends it. */
function begin(own: Window, title: string, setRoot: (root: HTMLElement | null) => void, now: () => Now): () => void {
  own.document.title = title
  let undress = dress(document, own.document)
  const base = own.document.createElement("div")
  base.className = "flex h-screen min-w-0 flex-col overflow-hidden bg-abyss text-ink"
  own.document.body.append(base)
  setRoot(base)
  let quiet = passKeys(own)
  const look = () => {
    const old = now().box
    const next = { x: own.screenX, y: own.screenY, w: own.innerWidth, h: own.innerHeight }
    if (next.w > 0 && (!old || old.x !== next.x || old.y !== next.y || old.w !== next.w || old.h !== next.h)) now().onBox(next)
  }
  const timer = window.setInterval(() => {
    if (!own.closed) {
      // A system that loads the empty page once more takes away what is on it.
      if (own.document.body && !own.document.body.contains(base)) {
        undress()
        undress = dress(document, own.document)
        quiet()
        quiet = passKeys(own)
        own.document.title = title
        own.document.body.append(base)
      }
      return look()
    }
    window.clearInterval(timer)
    quiet()
    now().onClose()
  }, 500)
  const shut = () => own.close()
  window.addEventListener("pagehide", shut)
  return () => {
    window.clearInterval(timer)
    window.removeEventListener("pagehide", shut)
    quiet()
    undress()
    setRoot(null)
    own.close()
  }
}

/**
 * Its children in a window of their own, for another screen. They stay a part
 * of this page: what they show and do is the same as in it. The window goes
 * when the page does.
 */
export function OwnWindow({ title, box, onBox, onClose, children }: Props) {
  const [root, setRoot] = useState<HTMLElement | null>(null)
  const [blocked, setBlocked] = useState(false)
  const [tries, setTries] = useState(0)
  const now = useRef({ box, onBox, onClose })
  useEffect(() => {
    now.current = { box, onBox, onClose }
  })
  useEffect(() => {
    let end = () => {}
    // A moment later, so that an effect that is only tried opens no window.
    const soon = window.setTimeout(() => {
      const { x, y, w, h } = now.current.box ?? { x: null, y: null, w: 640, h: 480 }
      const place = [x, y, w, h].map((n) => (n === null ? "" : Math.round(n)))
      // The address says it once more, for an app whose system keeps the
      // features to itself. The page stays an empty one.
      const own = window.open(`about:blank#${place.join(",")}`, "_blank", `popup,width=${place[2]},height=${place[3]}${x === null ? "" : `,left=${place[0]},top=${place[1]}`}`)
      setBlocked(!own)
      if (own) end = begin(own, title, setRoot, () => now.current)
    })
    return () => {
      window.clearTimeout(soon)
      end()
    }
  }, [title, tries])
  if (blocked) {
    return (
      <p role="status" className="flex items-center gap-2 border-b border-line px-2 py-1 text-xs">
        The window of {title} did not open by itself.
        <Button size="sm" variant="outline" onClick={() => setTries((n) => n + 1)}>Open it</Button>
        <Button size="sm" variant="ghost" onClick={onClose}>Show it here</Button>
      </p>
    )
  }
  return root && createPortal(children, root)
}
