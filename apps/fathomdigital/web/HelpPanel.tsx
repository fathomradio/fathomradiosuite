import { canPicture, internetUse, KeyList, LogView, Manual, PICTURE_KEYS, SupportReport, ZOOM_KEYS } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"
import type { ComponentProps } from "react"

import { windowZoom } from "./zoom.ts"
import README from "../README.md?raw"

/** Every mode has its own part of the README. What is for people who build the app stays out. */
const MANUAL = articles(README.replace(/^### /gm, "## "), ["Outside code", "Architecture", "Workspace", "Build and test", "Docs", "License"])

const KEYS = [
  ["Esc", "Stop sending"],
  ["Ctrl+Enter", "Send what is in the message field"],
  ["Arrow keys", "Move through the pictures or charts when their list is focused. Home and End go to the first and last"],
] as const

const INTERNET = [...internetUse("FathomDigital"), { feature: "Winlink messages", asks: "The Winlink servers", tells: "Your call, proof that you know your password, and the messages you wrote. Winlink messages are not encrypted" }]

function InternetTable() {
  return (
    <div className="overflow-x-auto text-sm">
      <p className="mb-2">Each of these is off until you turn it on. Nothing else in FathomDigital uses the internet.</p>
      <table className="w-full text-left">
        <thead className="text-muted">
          <tr>{["Feature", "Whom it asks", "What it tells them"].map((name) => <th key={name} scope="col" className="py-1 pr-4 font-medium">{name}</th>)}</tr>
        </thead>
        <tbody>
          {INTERNET.map((use) => (
            <tr key={use.feature} className="border-t border-line align-top">
              <th scope="row" className="py-1 pr-4 font-normal">{use.feature}</th>
              <td className="py-1 pr-4">{use.asks}</td>
              <td className="py-1">{use.tells}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}

export const HelpPanel = ({ report, log }: { report: Omit<ComponentProps<typeof SupportReport>, "name">; log: ComponentProps<typeof LogView> }) => (
  <div className="flex flex-col gap-6">
    <Manual articles={MANUAL} storageKey="fathomdigital.help.place" />
    <section>
      <h3 className="mb-2 font-medium">Keys</h3>
      <KeyList app="FathomDigital" groups={[{ title: "Everywhere", keys: KEYS }, ...(windowZoom ? [{ title: "Window", keys: [...ZOOM_KEYS, ...(canPicture() ? PICTURE_KEYS : [])] }] : [])]} />
    </section>
    <section>
      <h3 className="mb-2 font-medium">Network activity</h3>
      <InternetTable />
    </section>
    <SupportReport {...report} name="fathomdigital-report" />
    <LogView {...log} />
  </div>
)
