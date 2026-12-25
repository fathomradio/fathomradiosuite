import { canPicture, InternetList, KeyList, LogView, Manual, PICTURE_KEYS, SupportReport, ZOOM_KEYS } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"
import type { ComponentProps } from "react"

import { windowZoom } from "./zoom.ts"
import README from "../README.md?raw"

/** Every mode has its own part of the README. What is for people who build the app stays out. */
const MANUAL = articles(README.replace(/^### /gm, "## "), ["Clean-room MIT", "Architecture", "Workspace", "Build and test", "Docs", "License"])

const KEYS = [
  ["Esc", "Stop sending"],
  ["Ctrl+Enter", "Send what is in the message field"],
  ["Arrow keys", "Move through the pictures or charts when their list is focused. Home and End go to the first and last"],
] as const

export const HelpPanel = ({ report, log }: { report: Omit<ComponentProps<typeof SupportReport>, "name">; log: ComponentProps<typeof LogView> }) => (
  <div className="flex flex-col gap-6">
    <Manual articles={MANUAL} storageKey="fathomdigital.help.place" />
    <section>
      <h3 className="mb-2 font-medium">Keys</h3>
      <KeyList app="FathomDigital" groups={[{ title: "Everywhere", keys: KEYS }, ...(windowZoom ? [{ title: "Window", keys: [...ZOOM_KEYS, ...(canPicture() ? PICTURE_KEYS : [])] }] : [])]} />
    </section>
    <section>
      <h3 className="mb-2 font-medium">What uses the internet</h3>
      <InternetList app="FathomDigital" />
    </section>
    <SupportReport {...report} name="fathomdigital-report" />
    <LogView {...log} />
  </div>
)
