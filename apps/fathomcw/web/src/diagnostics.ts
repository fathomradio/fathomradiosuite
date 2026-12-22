// The text Settings → Diagnostics shows and copies: what the live decoder,
// the radio link and the spot port are doing, then the shell's newest log lines.

import type { LiveCounters } from "./squelch.ts"
import type { ShellDiagnostics } from "./spot-feed.ts"
import { rendererLine, type RendererStatus } from "@fathom/waterfall"
import { iqBalanceLine, listenerDiagnostics, type ListenerHealth } from "./listener-health.ts"

export type PageDiagnostics = {
  live: boolean
  input: string
  sampleRate: number | null
  squelchDb: number
  sensitivity: number
  /** The I/Q balance setting. Left out for audio input. */
  iqBalance?: boolean
  pitchHz: number
  sideband: string
  dialReference: string
  dialKhz: number
  maxFps: number
  renderer?: RendererStatus | null
  counters: LiveCounters | null
}

const fixed = (value: number | null | undefined, digits: number) =>
  typeof value === "number" && Number.isFinite(value) ? value.toFixed(digits) : "?"

/**
 * `listener` is set on a page served by a listener: the listener decodes, so
 * its health replaces the idle browser decoder's counters.
 */
export function diagnosticsText(
  page: PageDiagnostics,
  shell: ShellDiagnostics | null,
  now = new Date(),
  listener?: ListenerHealth | null,
): string {
  const lines: string[] = []
  lines.push(`Fathom diagnostics, ${now.toISOString().replace(/\.\d+Z$/, "Z")}`)
  if (shell) lines.push(`Desktop ${shell.version} on ${shell.os}`)
  lines.push("")
  if (listener !== undefined) {
    lines.push(...listenerDiagnostics(listener))
    lines.push(`  page: dial ${fixed(page.dialKhz, 3)} kHz, pitch ${page.pitchHz} Hz, ${page.sideband}, dial reads ${page.dialReference}`)
    if (page.renderer !== undefined) lines.push(`  waterfall drawing: set to ${page.renderer?.setting ?? "?"}. ${rendererLine(page.renderer ?? null)}`)
    return lines.join("\n")
  }
  lines.push("Live decode")
  lines.push(`  running: ${page.live ? "yes" : "no"}${page.input ? `, input ${page.input}` : ""}${page.sampleRate ? ` at ${page.sampleRate} Hz` : ""}`)
  const c = page.counters
  lines.push(`  channels followed: ${c ? c.heard : "?"}, shown above squelch: ${c ? c.shown : "?"}`)
  lines.push(`  characters printed: ${c ? c.chars : "?"}, spots waiting for copies: ${c ? c.unconfirmed : "?"}`)
  lines.push(`  input level: ${c?.levelDbfs == null ? "?" : `${fixed(c.levelDbfs, 1)} dBFS`}`)
  if (page.iqBalance !== undefined) lines.push(`  ${iqBalanceLine(page.iqBalance, c?.iq)}`)
  lines.push(`  squelch: ${page.squelchDb > 0 ? `${page.squelchDb} dB` : "off"}, sensitivity ${fixed(page.sensitivity, 1)}`)
  lines.push(`  tune: dial ${fixed(page.dialKhz, 3)} kHz, pitch ${page.pitchHz} Hz, ${page.sideband}, dial reads ${page.dialReference}`)
  lines.push(`  frame cap: ${page.maxFps > 0 ? `${page.maxFps} fps` : "match display"}`)
  if (page.renderer !== undefined) lines.push(`  waterfall drawing: set to ${page.renderer?.setting ?? "?"}. ${rendererLine(page.renderer ?? null)}`)
  if (shell) {
    lines.push("")
    lines.push("Radio")
    const cat = shell.cat
    lines.push(`  CAT: ${cat.state}${cat.link ? ` (${cat.link})` : ""}`)
    if (cat.frequencyHz) lines.push(`  dial ${fixed(cat.frequencyHz / 1000, 3)} kHz, mode ${cat.mode ?? "?"}, CW pitch ${cat.cwPitchHz ? `${cat.cwPitchHz} Hz` : "not read"}`)
    if (cat.error) lines.push(`  error: ${cat.error}`)
    const rig = shell.rigctld
    if (rig.state !== "off") {
      lines.push(`  managed rigctld: ${rig.state}${rig.pid ? `, pid ${rig.pid}` : ""}, restarts ${rig.restarts}${rig.version ? `, ${rig.version}` : ""}`)
      if (rig.error) lines.push(`  rigctld error: ${rig.error}`)
    }
    lines.push("")
    lines.push("Spot port")
    lines.push(`  loggers connected: ${shell.clients}, spots sent: ${shell.spots.sent}, repeats held back: ${shell.spots.repeats}`)
    lines.push("")
    lines.push(`Log${shell.logFile ? ` (${shell.logFile})` : ""}`)
    const recent = shell.log.slice(-60)
    if (!recent.length) lines.push("  (empty)")
    for (const line of recent) lines.push(`  ${line}`)
    if (rig.log.length) {
      lines.push("")
      lines.push("rigctld output")
      for (const line of rig.log.slice(-20)) lines.push(`  ${line}`)
    }
  }
  return lines.join("\n")
}
