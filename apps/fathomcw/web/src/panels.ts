// The panels of the page, for the workspace that the Fathom apps share. Off
// by default: the waterfall with the tuned station, beside the spots.
import { panelSet } from "@fathom/ui/panels"

export const PANELS = panelSet("fathom.workspace", [
  { id: "waterfall", name: "Waterfall", place: "middle", shown: true },
  { id: "tuned", name: "Tuned station", place: "bottom", shown: true },
  { id: "spots", name: "Spots", place: "right", shown: true },
  { id: "copy", name: "Decoded text", place: "right", shown: true },
], { bottom: 25 })
