import { Button, InternetList, Manual, SupportReport } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"
import { useRef } from "react"

import CARGO from "../Cargo.toml?raw"
import README from "../README.md?raw"

const VERSION = /^version = "(.+)"/m.exec(CARGO)?.[1] ?? "unknown"
/** Every task has its own part of the README. */
const MANUAL = articles(README.replace(/^### /gm, "## "), ["Verify"])

/** The manual, in a window beside the map. */
export function Help({ report, known }: { report: (version: string) => string; known?: readonly string[] }) {
  const dialog = useRef<HTMLDialogElement>(null)
  return (
    <>
      <Button size="sm" variant="ghost" onClick={() => dialog.current?.showModal()}>Help</Button>
      <dialog ref={dialog} aria-label="Help" className="fixed inset-y-0 right-0 left-auto m-0 h-full max-h-none w-[36rem] max-w-full overflow-y-auto border-l border-line bg-panel p-4 text-ink backdrop:bg-black/40"
        onClick={e => { if (e.target === e.currentTarget) e.currentTarget.close() }}>
        <div className="mb-4 flex items-center justify-between">
          <h2 className="font-semibold">Help</h2>
          <Button size="sm" variant="ghost" onClick={() => dialog.current?.close()}>Close</Button>
        </div>
        <div className="flex flex-col gap-6">
          <Manual articles={MANUAL} storageKey="fathomsatellite.help.place" />
          <section>
            <h3 className="mb-2 font-medium">What uses the internet</h3>
            <InternetList app="FathomSatellite" />
          </section>
          <SupportReport make={() => report(VERSION)} known={known} name="fathomsatellite-report" />
        </div>
      </dialog>
    </>
  )
}
