// The radio's mode name (Hamlib, flrig, Kenwood) as a sideband, the same
// table as fathom-core's Sideband::from_rig. Null for modes that are not a
// CW or SSB receiver (FM, AM, RTTY): those keep the CW default.

const USB = new Set(["USB", "PKTUSB", "PKT-USB", "USB-D", "USBD", "USB-DATA", "DATA-U", "DATA-USB", "DIGU"])
const LSB = new Set(["LSB", "PKTLSB", "PKT-LSB", "LSB-D", "LSBD", "LSB-DATA", "DATA-L", "DATA-LSB", "DIGL"])

export function sidebandFromRig(mode: string | null | undefined): "cw" | "cw-r" | "usb" | "lsb" | null {
  const name = (mode ?? "").trim().toUpperCase()
  if (name === "CW" || name === "CWU" || name === "CW-U") return "cw"
  if (name === "CWR" || name === "CW-R" || name === "CWL") return "cw-r"
  if (USB.has(name)) return "usb"
  if (LSB.has(name)) return "lsb"
  return null
}

/** What "Auto" means for a radio in this mode: a carrier dial on CW, a suppressed-carrier dial on SSB. */
export function autoTune(mode: string | null | undefined): { sideband: string; dial: string } {
  const sideband = sidebandFromRig(mode) ?? "cw"
  return { sideband, dial: sideband === "usb" || sideband === "lsb" ? "suppressed" : "carrier" }
}
