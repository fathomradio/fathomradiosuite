// Pictures for the APRS symbols on the map.

import { MapPin } from "lucide-react"

import { overlayOf, pictureOf } from "./picture-names.ts"

/** The picture for a symbol's name, with its overlay character. One that is not known is a plain mark. */
export function Picture({ name }: { name: string | null }) {
  const Icon = (name && pictureOf(name)) || MapPin
  const overlay = name && overlayOf(name)
  return (
    <>
      <Icon x={-7} y={-7} size={14} strokeWidth={2} aria-hidden />
      {overlay && <text x={5} y={11} fontSize={9} fontWeight={700} fill="currentColor" stroke="var(--color-panel)" strokeWidth={3} paintOrder="stroke" aria-hidden>{overlay}</text>}
    </>
  )
}
