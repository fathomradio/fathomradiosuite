// The panels of the page, for the workspace that the Fathom apps share. Off at
// first. The line to send stays under them, so that Stop is always there.
import { panelSet } from "@fathom/ui/panels"

export const PANELS = panelSet("fathomdigital.workspace", [
  { id: "waterfall", name: "Waterfall", place: "middle", shown: true },
  { id: "reading", name: "What is read", place: "right", shown: true },
  { id: "scope", name: "Band scope", place: "bottom", shown: false },
])

export type Workspace = ReturnType<typeof PANELS.read>
