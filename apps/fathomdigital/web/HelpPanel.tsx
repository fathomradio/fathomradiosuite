import { Manual } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"

import README from "../README.md?raw"

/** Every mode has its own part of the README. What is for people who build the app stays out. */
const MANUAL = articles(README.replace(/^### /gm, "## "), ["Clean-room MIT", "Architecture", "Workspace", "Build and test", "Docs", "License"])

export const HelpPanel = () => <Manual articles={MANUAL} storageKey="fathomdigital.help.place" />
