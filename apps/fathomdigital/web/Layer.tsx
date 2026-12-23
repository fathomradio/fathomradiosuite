import { useEffect, useRef, type ReactNode } from "react"
import { Button, cn } from "@fathom/ui"

/** A drawer on the right. The browser keeps the focus inside and closes it on Escape. */
export function Layer({ title, wide = false, onClose, children }: { title: string; /** Room for a map. */ wide?: boolean; onClose: () => void; children: ReactNode }) {
  const dialog = useRef<HTMLDialogElement>(null)
  useEffect(() => {
    dialog.current?.showModal()
  }, [])
  return (
    <dialog
      ref={dialog}
      aria-label={title}
      className={cn("fixed inset-y-0 right-0 left-auto m-0 h-full max-h-none max-w-full overflow-y-auto border-l border-line bg-panel p-4 text-ink backdrop:bg-black/40", wide ? "w-[68rem]" : "w-[28rem]")}
      onClose={onClose}
      onClick={(e) => e.target === e.currentTarget && dialog.current?.close()}
    >
      <div className="flex flex-col gap-4">
        <div className="flex items-center justify-between">
          <h2 className="font-semibold">{title}</h2>
          <Button variant="ghost" size="sm" onClick={() => dialog.current?.close()}>Close</Button>
        </div>
        {children}
      </div>
    </dialog>
  )
}

export const FIELD = "h-9 min-w-0 rounded-md border border-line bg-panel px-2 text-sm text-ink"
