import { Button, dismissOnBackdrop, InternetList, KeyList, Manual, SupportReport } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"
import { useRef, useState } from "react"

import CARGO from "../Cargo.toml?raw"
import README from "../README.md?raw"

const VERSION = /^version = "(.+)"/m.exec(CARGO)?.[1] ?? "unknown"
/** Every task has its own part of the README. */
const MANUAL = articles(README.replace(/^### /gm, "## "), ["Verify"])

const KEYS = [
  { title: "On the list of passes", keys: [["Up / Down", "Previous or next pass"], ["Page Up / Page Down", "Ten passes up or down"], ["Home / End", "First or last pass"]] },
  { title: "On the map", keys: [["Arrow keys", "Move the map"], ["+ / −", "Zoom in or out"], ["0", "The whole map"]] },
] as const

/** The manual, in a window beside the map. */
export function Help({ report, known, folder }: { report: (version: string) => string; known?: readonly string[]; folder?: { path: string; show: () => Promise<unknown> } | null }) {
  const dialog = useRef<HTMLDialogElement>(null)
  const [said, setSaid] = useState("")
  return (
    <>
      <Button size="sm" variant="ghost" onClick={() => dialog.current?.showModal()}>Help</Button>
      <dialog ref={dialog} aria-label="Help" className="fixed inset-y-0 right-0 left-auto m-0 h-full max-h-none w-[36rem] max-w-full overflow-y-auto border-l border-line bg-panel p-4 text-ink backdrop:bg-black/40"
        {...dismissOnBackdrop}>
        <div className="sticky -top-4 z-10 mb-4 flex items-center justify-between gap-3 border-b border-line bg-panel py-3">
          <h2 className="font-semibold">Help</h2>
          <Button size="sm" variant="ghost" onClick={() => dialog.current?.close()}>Close</Button>
        </div>
        <div className="flex flex-col gap-6">
          <Manual articles={MANUAL} storageKey="fathomsatellite.help.place" />
          <KeyList app="FathomSatellite" groups={KEYS} />
          <section>
            <h3 className="mb-2 font-medium">Network activity</h3>
            <InternetList app="FathomSatellite" />
          </section>
          {folder && (
            <section className="flex flex-col items-start gap-2 text-sm">
              <h3 className="font-medium">Data folder</h3>
              <p className="text-muted">Downloads and settings of the local app are in <code className="font-mono text-xs [overflow-wrap:anywhere]">{folder.path}</code></p>
              <Button size="sm" variant="outline" onClick={() => void folder.show().then(() => setSaid(""), (e: Error) => setSaid(e.message))}>Open data folder</Button>
              {said && <p role="status" className="text-xs text-muted">{said}</p>}
            </section>
          )}
          <SupportReport make={() => report(VERSION)} known={known} name="fathomsatellite-report" />
        </div>
      </dialog>
    </>
  )
}
