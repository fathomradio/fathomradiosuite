import { Button } from "@fathom/ui"

import { setupLine, type Step, type StepPlace } from "./setup.ts"

/** The first steps, with what is set and a way to each. */
export function SetupPanel({ steps, onGo }: { steps: Step[]; onGo: (place: StepPlace) => void }) {
  return (
    <div className="flex flex-col gap-3 text-sm">
      <p className="text-muted">You can log a contact without any of these. Each one you set up adds something.</p>
      <p role="status" className="font-medium">{setupLine(steps)}</p>
      <ul>
        {steps.map((s) => (
          <li key={s.name} className="flex items-center gap-3 border-t border-line py-2">
            <span className={`w-16 shrink-0 ${s.done ? "text-muted" : "text-amber"}`}>{s.done ? "Set" : "Not set"}</span>
            <span className="min-w-0 flex-1 [overflow-wrap:anywhere]"><span className="font-medium">{s.name}</span><span className="block text-muted">{s.says}</span></span>
            <Button size="sm" variant={s.done ? "ghost" : "outline"} aria-label={`${s.done ? "Change" : s.act}: ${s.name}`} onClick={() => onGo(s.place)}>{s.done ? "Change…" : `${s.act}…`}</Button>
          </li>
        ))}
      </ul>
    </div>
  )
}
