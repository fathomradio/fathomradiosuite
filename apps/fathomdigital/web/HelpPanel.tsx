import { HelpWindow, LogView, Manual, SupportReport, type HelpTab } from "@fathom/ui"
import { articles } from "@fathom/ui/manual"
import type { ComponentProps } from "react"

import { windowZoom } from "./zoom.ts"
import README from "../README.md?raw"

/** Every mode has its own part of the README. What is for people who build the app stays out. */
const MANUAL = articles(README.replace(/^### /gm, "## "), ["Outside code", "Architecture", "Workspace", "Build and test", "Docs", "License"])

const KEYS = [{
  title: "FathomDigital",
  keys: [
    ["Esc", "Stop transmitting"],
    ["Ctrl+Enter", "Transmit the message you are writing"],
    ["Arrow keys", "Move through the pictures or charts when their list has the focus. Home and End go to the first and last"],
  ],
}] as const

const INTERNET = [{ app: "FathomDigital", feature: "Winlink messages", asks: "The Winlink servers", tells: "Your callsign, proof that you know your password, and the messages you wrote. Winlink messages are not encrypted" }] as const

const START = [
  "Connect your radio's receive audio to this computer. In **Settings**, under **Audio**, choose that audio input. To try the app without a radio, choose **Test signals**.",
  "In **Settings**, under **Station**, enter your callsign and grid square.",
  "Choose a mode at the top, such as FT8, and tune the radio to a frequency where that mode is used. **Frequency** lists them.",
  "Press **Start listening**. Signals appear on the waterfall, and their text appears beside it.",
  "In modes with one signal, such as BPSK31, click a signal on the waterfall to decode it.",
  "To transmit you need a license. Choose an audio output in **Settings**, allow transmitting on the Station page, write a message below and press **Transmit**. **Esc** stops it.",
]

type Props = { open: HelpTab | null; onClose: () => void; version?: string; report: Omit<ComponentProps<typeof SupportReport>, "name">; log: ComponentProps<typeof LogView> }

export const HelpPanel = ({ open, onClose, version, report, log }: Props) => (
  <HelpWindow
    app="FathomDigital" version={version} start={START} keys={KEYS} desktop={windowZoom !== null} internet={INTERNET} open={open} onClose={onClose}
    manual={<Manual articles={MANUAL} storageKey="fathomdigital.help.place" />}
    about={<><SupportReport {...report} name="fathomdigital-report" /><LogView {...log} /></>}
  />
)
