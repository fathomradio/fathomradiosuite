import { Button } from "@fathom/ui"

import { HINT_KINDS, type Hint, type HintKind } from "./hints.ts"

/** What may be worth a look, folded away until it is opened. */
export function HintList({ hints, muted, onMute, onShow }: { hints: Hint[]; muted: HintKind[]; onMute: (kind: HintKind, on: boolean) => void; onShow: (spot: string) => void }) {
  return (
    <details className="border-b border-line px-2 py-1 text-xs">
      <summary className="cursor-pointer text-muted">Worth a look: {hints.length || "nothing now"}</summary>
      <ul aria-label="Worth a look" className="my-1 flex flex-col gap-1">
        {hints.map((h) => (
          <li key={h.text} className="flex flex-wrap items-center gap-1">
            <span className="mr-auto">{h.text}</span>
            {h.spot && <Button size="sm" variant="ghost" onClick={() => onShow(h.spot!)}>Select</Button>}
          </li>
        ))}
      </ul>
      <div role="group" aria-label="Kinds" className="flex flex-wrap gap-3 text-muted">
        {HINT_KINDS.map(([kind, name]) => (
          <label key={kind} className="flex items-center gap-1"><input type="checkbox" checked={!muted.includes(kind)} onChange={(e) => onMute(kind, !e.target.checked)} />{name}</label>
        ))}
      </div>
    </details>
  )
}
