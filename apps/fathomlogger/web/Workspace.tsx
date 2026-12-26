import { ArrangePanels, Button, type Workspace } from "@fathom/ui"

import { BUTTONS, moveButton, PANELS, USUAL_BUTTONS, type Buttons, type PanelId } from "./workspace.ts"

/** Which panels are shown and where, and the buttons at the top. */
export function ArrangePanel({ all, onChange, buttons, onButtons }: { all: Workspace<PanelId>; onChange: (next: Workspace<PanelId>) => void; buttons: Buttons; onButtons: (next: Buttons) => void }) {
  const move = (label: string, step: (by: -1 | 1) => void) => ([-1, 1] as const).map((by) => (
    <Button key={by} size="sm" variant="ghost" className="h-7" aria-label={`Move ${label} ${by < 0 ? "earlier" : "later"}`} onClick={() => step(by)}>{by < 0 ? "↑" : "↓"}</Button>
  ))
  return (
    <div className="flex flex-col gap-4 text-sm">
      <ArrangePanels set={PANELS} all={all} onChange={onChange} without="Without it, the log or the map is shown, with the spots beside the log. Alt+W goes from panel to panel." />
      <section>
        <h3 className="font-medium">Buttons at the top</h3>
        <ul className="mt-2">
          {buttons.order.map((id) => {
            const name = BUTTONS.find(([b]) => b === id)![1]
            return (
              <li key={id} className="flex items-center gap-2 border-t border-line py-1">
                <label className="flex min-w-40 items-center gap-2"><input type="checkbox" checked={!buttons.hidden.includes(id)} onChange={(e) => onButtons({ ...buttons, hidden: e.target.checked ? buttons.hidden.filter((h) => h !== id) : [...buttons.hidden, id] })} />{name}</label>
                {move(`the button ${name}`, (by) => onButtons(moveButton(buttons, id, by)))}
              </li>
            )
          })}
        </ul>
        <Button size="sm" variant="outline" className="mt-2" onClick={() => onButtons(USUAL_BUTTONS)}>Buttons as they came</Button>
        <p className="mt-1 text-xs text-muted">Arrange…, Help and Settings always stay.</p>
      </section>
    </div>
  )
}
