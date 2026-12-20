// Words and checks for the QSL dialog. The logbook keeps the card state in
// the contacts' ADIF fields; this file only describes it.

import type { CardView, QslRoute } from "./api.ts"

export const ROUTES: [QslRoute, string][] = [
  ["bureau", "Bureau"],
  ["direct", "Direct"],
  ["manager", "Manager"],
  ["electronic", "Electronic"],
]

export const QSL_LAYOUT_KEY = "fathomlogger.qsl.layout"

/** Labels three across a page, or one card per page. */
export type QslLayout = "labels" | "cards"

export function routeName(route: QslRoute): string {
  return ROUTES.find(([r]) => r === route)?.[1] ?? route
}

/** `K1ABC via K1AMXT`, or just the call. */
export function cardTo(card: CardView): string {
  return card.via ? `${card.call} via ${card.via}` : card.call
}

/** Every contact id on `cards`, for marking them sent after printing. */
export function cardIds(cards: CardView[]): number[] {
  return cards.flatMap((c) => c.rows.map((r) => r.id))
}

/** `3 cards, 5 contacts`. */
export function queueNote(cards: CardView[]): string {
  const n = cardIds(cards).length
  return `${cards.length} card${cards.length === 1 ? "" : "s"}, ${n} contact${n === 1 ? "" : "s"}`
}

/** Contacts per card, from the form: a whole number from 1 to 20. */
export function perCardFrom(raw: string): number | string {
  const n = Number(raw.trim())
  return Number.isInteger(n) && n >= 1 && n <= 20 ? n : "Contacts per card must be a whole number from 1 to 20"
}
