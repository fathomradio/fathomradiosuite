// What differs between the modes of a practice: how long a message lasts, how
// it is spoken, and what a receiver of a text mode prints of it.

import type { ContestDefinition } from "./api.ts"
import { spelled } from "./speech.ts"

/** In each family the first that the contest counts is practised. */
const FAMILIES: readonly (readonly [string, string][])[] = [
  [["CW", "CW"]],
  [["SSB", "PH"], ["FM", "FM"], ["AM", "PH"]],
  [["RTTY", "RY"], ["PSK31", "DG"], ["PSK63", "DG"], ["PSK125", "DG"]],
]

/** The modes of the contest that can be practised: Morse, one on phone and one that prints text. */
export function practiceModes(d: ContestDefinition | null | undefined): string[] {
  const counts = ([mode, group]: readonly [string, string]) => {
    const own = d?.threeModes ? ({ FM: "PH", RY: "DG" }[group] ?? group) : d?.digitalAsCw && group !== "PH" && group !== "FM" ? "CW" : group
    const names = mode === "PSK31" ? ["PSK31", "PSK"] : [mode]
    return (!d?.modes?.length || d.modes.includes(group) || d.modes.includes(own))
      && (!d?.onlyModes?.length || names.some((name) => d.onlyModes!.includes(name)))
      && !names.some((name) => d?.notModes?.includes(name))
  }
  return FAMILIES.flatMap((family) => family.find(counts)?.[0] ?? [])
}

export type PracticeKind = "cw" | "phone" | "text"
export const kindOf = (mode: string): PracticeKind => (["SSB", "FM", "AM"].includes(mode) ? "phone" : /^(RTTY|PSK)/.test(mode) ? "text" : "cw")

/** A usual dial for the mode, where contests are heard. */
export const DIALS: Record<string, number> = { CW: 14_025_000, SSB: 14_200_000, AM: 14_286_000, FM: 29_600_000, RTTY: 14_085_000, PSK31: 14_070_000, PSK63: 14_072_000, PSK125: 14_072_000 }

/** How long a letter of a text takes, in ms, by the usual speed of the PSK modes. In RTTY it is seven and a half bits at 45.45 baud, and the shifts take time too. */
const LETTER_MS: Record<string, number> = { PSK31: 240, PSK63: 120, PSK125: 60 }
export const letterMs = (mode: string, text: string): number =>
  LETTER_MS[mode] ?? (teleprinted(text).length * 7500) / 45.45 / Math.max(1, text.length)

/** What a voice says for the words that are not a call, a number or a name. */
const SAID: Record<string, string> = { CQ: "C Q", TEST: "contest", TU: "thank you", AGN: "again", NR: "number", "QRL?": "is the frequency in use", "?": "say again", "NR?": "number again", KW: "kilowatt", QRZ: "Q R Zed", DX: "D X", "73": "seventy three" }
const DIGITS = "zero one two three four five six seven eight nine".split(" ")

/** A message as an operator says it: calls and short words by the phonetic alphabet, numbers by their digits. */
export function spoken(text: string, names: readonly string[] = []): string {
  const say = (word: string): string => {
    if (SAID[word]) return SAID[word]
    if (names.includes(word) || (word.length > 4 && /^[A-Z]+$/.test(word))) return word[0] + word.slice(1).toLowerCase()
    return [...word].map((c) => (/\d/.test(c) ? DIGITS[Number(c)]! : c === "?" ? "again" : /[A-Z/]/.test(c) ? spelled(c, "words") : "")).filter(Boolean).join(" ")
  }
  return text.toUpperCase().split(/\s+/).filter(Boolean).map(say).filter(Boolean).join(", ")
}

/** About how long a voice at its usual speed takes for it, in ms. */
export const spokenMs = (text: string, rate: number): number => (spoken(text).split(" ").filter(Boolean).length * 400) / rate

// The teleprinter alphabet of RTTY, by its five bits, the first bit lowest.
const LETTERS = "\0E\nA SIU\rDRJNFCKTZLWHYPQOBG\x0eMXV\x0f"
const FIGURES = "\x003\n- \x0787\r$4',!:(5\")2#6019?&\x0e./;\x0f"
const TO_FIGURES = 27
const TO_LETTERS = 31

/** The five-bit codes for a text, with a shift wherever letters and figures change. */
export function teleprinted(text: string): number[] {
  const codes = [TO_LETTERS]
  let shift = TO_LETTERS
  for (const c of text.toUpperCase()) {
    const [letter, figure] = [LETTERS.indexOf(c), FIGURES.indexOf(c)]
    const [want, code] = letter >= 0 ? [c === " " ? shift : TO_LETTERS, letter] : [TO_FIGURES, figure]
    if (code < 0) continue
    if (want !== shift) codes.push(want)
    shift = want
    codes.push(code)
  }
  return codes
}

/** A text as it prints when each letter goes wrong with this `chance`, 0 to 1. */
export const garbled = (text: string, chance: number, dice: () => number): string =>
  [...text].map((c) => (c !== " " && dice() < chance ? "ETAOINSHRDLU37509"[Math.floor(dice() * 17)]! : c)).join("")

export type ScreenLine = { mine: boolean; text: string }
type Printed = { mine: boolean; text: string; from: number; letterMs: number }

/** What the receiver prints, one line for each message, as a decoder of several signals does. */
export class PracticeScreen {
  private all: Printed[] = []

  add(line: { mine: boolean; text: string; letterMs: number; inMs: number }, now: number): void {
    // Nobody is received while the operator sends, and a message with another end takes its own place.
    if (line.mine) this.cut(now, line.inMs < 0)
    this.all = [...this.all, { mine: line.mine, text: line.text, from: now + line.inMs, letterMs: line.letterMs }].slice(-30)
  }

  /** End every line where it is. */
  cut(now: number, mineGoesOn = false): void {
    const last = this.all.filter((l) => l.mine).at(-1)
    this.all = this.all
      .filter((l) => !(mineGoesOn && l === last))
      .map((l) => ({ ...l, text: l.text.slice(0, this.out(l, now)) }))
      .filter((l) => l.text)
  }

  private out(l: Printed, now: number): number {
    return Math.max(0, Math.ceil((now - l.from) / l.letterMs))
  }

  lines(now: number, most = 6): ScreenLine[] {
    return this.all
      .map((l) => ({ mine: l.mine, text: l.text.slice(0, this.out(l, now)) }))
      .filter((l) => l.text)
      .slice(-most)
  }

  clear(): void {
    this.all = []
  }
}
