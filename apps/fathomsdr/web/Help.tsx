import { Button, Manual } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"
import { useRef } from "react"

import README from "../README.md?raw"

/** Every task has its own part of the README. */
const MANUAL = articles(README.replace(/^### /gm, "## "), ["Verify"])

/** The manual, in a window beside the recording. It plays on. */
export function Help() {
  const dialog = useRef<HTMLDialogElement>(null)
  return (
    <>
      <Button size="sm" variant="ghost" className="ml-auto" onClick={() => dialog.current?.showModal()}>Help</Button>
      <dialog ref={dialog} aria-label="Help" className="fixed inset-y-0 right-0 left-auto m-0 h-full max-h-none w-[36rem] max-w-full overflow-y-auto border-l border-line bg-panel p-4 text-ink backdrop:bg-black/40"
        onClick={e => { if (e.target === e.currentTarget) e.currentTarget.close() }}>
        <div className="mb-4 flex items-center justify-between">
          <h2 className="font-semibold">Help</h2>
          <Button size="sm" variant="ghost" onClick={() => dialog.current?.close()}>Close</Button>
        </div>
        <Manual articles={MANUAL} storageKey="fathomsdr.help.place" />
      </dialog>
    </>
  )
}
