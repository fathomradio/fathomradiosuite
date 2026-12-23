import { Button } from "@fathom/ui"
import { useState } from "react"

import { BANDS } from "./bandmap.ts"
import type { SpotRow } from "./bus.ts"
import { RulesPanel } from "./RulesPanel.tsx"
import { FEEDS, isScope, ownFor, RULE_MODES, scopeName, type Rules, type RuleSet, type Scope } from "./rules.ts"

const NEW: Scope = { band: "", feed: "", modes: [] }

/** The usual rules, and sets of their own for a band, a feed or kinds of mode. */
export function ScopedRules({ rules, spot, field, onChange }: {
  rules: Rules
  spot: SpotRow | null
  field: string
  onChange: (next: Rules) => void
}) {
  // Start with the set the selected spot follows, so one click changes what it follows.
  const [at, setAt] = useState(() => (spot ? ownFor(rules, spot) : -1))
  const [draft, setDraft] = useState<Scope | null>(null)
  const own = rules.own[at]
  const { own: others, ...usual } = rules
  const taken = draft !== null && others.some((o) => scopeName(o) === scopeName(draft))
  const change = (next: RuleSet) =>
    onChange(own ? { ...rules, own: others.map((o, n) => (n === at ? { ...o, rules: next } : o)) } : { ...next, own: others })
  return (
    <>
      <section aria-label="Rules for" className="mb-4 flex flex-col gap-2 text-sm">
        <div className="flex flex-wrap items-center gap-2">
          <label>Rules for{" "}
            <select className={field} value={own ? at : -1} onChange={(e) => setAt(Number(e.target.value))}>
              <option value={-1}>{others.length ? "all other spots" : "all spots"}</option>
              {others.map((o, n) => <option key={scopeName(o)} value={n}>{scopeName(o)}</option>)}
            </select>
          </label>
          <Button size="sm" variant="ghost" onClick={() => setDraft(draft ? null : NEW)}>Own rules for…</Button>
          {own && <Button size="sm" variant="ghost" aria-label={`Remove the rules for ${scopeName(own)}`} onClick={() => {
            onChange({ ...rules, own: others.filter((_, n) => n !== at) })
            setAt(-1)
          }}>Remove</Button>}
        </div>
        {draft && (
          <form aria-label="Own rules" className="flex flex-wrap items-center gap-3" onSubmit={(e) => {
            e.preventDefault()
            if (!isScope(draft) || taken) return
            // It starts as a copy, to be changed from there.
            onChange({ ...rules, own: [...others, { ...draft, rules: own?.rules ?? usual }] })
            setAt(others.length)
            setDraft(null)
          }}>
            <select aria-label="Band with its own rules" className={field} value={draft.band} onChange={(e) => setDraft({ ...draft, band: e.target.value })}>
              <option value="">Any band</option>
              {Object.keys(BANDS).map((b) => <option key={b}>{b}</option>)}
            </select>
            <select aria-label="Feed with its own rules" className={field} value={draft.feed} onChange={(e) => setDraft({ ...draft, feed: e.target.value as Scope["feed"] })}>
              {FEEDS.map(([f, label]) => <option key={f} value={f}>{label}</option>)}
            </select>
            {RULE_MODES.map((m) => (
              <label key={m} className="flex items-center gap-1">
                <input type="checkbox" checked={draft.modes.includes(m)} onChange={(e) => setDraft({ ...draft, modes: RULE_MODES.filter((x) => (x === m ? e.target.checked : draft.modes.includes(x))) })} />
                {m}
              </label>
            ))}
            <Button size="sm" type="submit" disabled={!isScope(draft) || taken}>Add</Button>
          </form>
        )}
        {others.length > 1 && <p className="text-xs text-muted">A spot follows the first set above that covers it.</p>}
      </section>
      <RulesPanel key={at} rules={own?.rules ?? usual} spot={spot} field={field} onChange={change} />
    </>
  )
}
