import { Manual, SupportReport } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"
import type { ComponentProps } from "react"

import README from "../README.md?raw"

/** Every mode has its own part of the README. What is for people who build the app stays out. */
const MANUAL = articles(README.replace(/^### /gm, "## "), ["Clean-room MIT", "Architecture", "Workspace", "Build and test", "Docs", "License"])

export const HelpPanel = ({ report }: { report: Omit<ComponentProps<typeof SupportReport>, "name"> }) => (
  <div className="flex flex-col gap-6">
    <Manual articles={MANUAL} storageKey="fathomdigital.help.place" />
    <SupportReport {...report} name="fathomdigital-report" />
  </div>
)
