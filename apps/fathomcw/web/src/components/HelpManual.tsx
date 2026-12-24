import { Manual } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"

import README from "../../../README.md?raw"

/** What is for people who build the app stays out. */
const MANUAL = articles(README, ["Building from source", "Testing and benchmarks", "Project layout", "License"])

export default function HelpManual() {
  return <Manual articles={MANUAL} storageKey="fathomcw.help.place" />
}
