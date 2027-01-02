// The radio's mode name (Hamlib, flrig, Kenwood) as a sideband, the same
// table as fathom-core's Sideband::from_rig. Null for a mode with no rule.

const CW = new Set(["CW", "CWU", "CW-U"])
const CWR = new Set(["CWR", "CW-R", "CWL", "CW-L"])
const USB = new Set([
  "USB", "ECSSUSB", "ISBUSB", "SAH",
  "PKTUSB", "PKT-USB", "USB-D", "USBD", "USB-DATA", "DATA-U", "DATA-USB", "DIGU",
  // Reversed RTTY and Kenwood PSK are on the upper sideband.
  "RTTYR", "RTTY-R", "RTTY_R", "FSKR", "FSK-R", "PSK",
  // AM and FM put the dial on the carrier: a carrier above it is a rising tone.
  // Digital voice modes ride on FM.
  "AM", "AMN", "AMS", "SAM", "DSB", "PKTAM", "FM", "FMN", "WFM", "PKTFM", "PKTFMN",
  "DSTAR", "D-STAR", "DD", "C4FM", "P25", "DPMR", "NXDN-VN", "NXDN-N", "DCR",
])
const LSB = new Set([
  "LSB", "ECSSLSB", "ISBLSB", "SAL",
  "PKTLSB", "PKT-LSB", "LSB-D", "LSBD", "LSB-DATA", "DATA-L", "DATA-LSB", "DIGL",
  "RTTY", "FSK", "PSKR", "PSK-R",
])

export type RigSideband = "cw" | "cw-r" | "usb" | "lsb"

export function sidebandFromRig(mode: string | null | undefined): RigSideband | null {
  const name = (mode ?? "").trim().toUpperCase()
  if (CW.has(name)) return "cw"
  if (CWR.has(name)) return "cw-r"
  if (USB.has(name)) return "usb"
  if (LSB.has(name)) return "lsb"
  return null
}

/** The sideband "Auto" uses: CW before any mode is read, USB for a mode with no rule. */
export function autoSideband(mode: string | null | undefined): RigSideband {
  const name = (mode ?? "").trim()
  if (!name) return "cw"
  return sidebandFromRig(name) ?? "usb"
}

/** What "Auto" means for a radio in this mode: a carrier dial on CW, a suppressed-carrier dial otherwise. */
export function autoTune(mode: string | null | undefined): { sideband: string; dial: string } {
  const sideband = autoSideband(mode)
  return { sideband, dial: sideband === "cw" || sideband === "cw-r" ? "carrier" : "suppressed" }
}

/** The line shown when spots assume USB because the mode has no rule. */
export function rigModeNote(mode: string | null | undefined): string | null {
  const name = (mode ?? "").trim()
  if (!name || sidebandFromRig(name)) return null
  return `Radio mode ${name} has no sideband rule in FathomCW; spots treat it as USB.`
}

/**
 * The sideband and dial reference in use. "Auto" sideband follows the radio
 * (`resolved`). "Auto" dial reference follows the sideband in use: a carrier
 * dial for CW and CW-R, a suppressed-carrier dial for USB and LSB. So a
 * sideband fixed to CW keeps a carrier dial while the radio sits in LSB.
 */
export function effectiveTune(
  sideband: string,
  dialReference: string,
  resolved: { sideband: string; dial: string },
): { sideband: string; dialReference: string } {
  const side = sideband === "auto" ? resolved.sideband : sideband
  if (dialReference !== "auto") return { sideband: side, dialReference }
  if (sideband === "auto") return { sideband: side, dialReference: resolved.dial }
  return { sideband: side, dialReference: side === "cw" || side === "cw-r" ? "carrier" : "suppressed" }
}
