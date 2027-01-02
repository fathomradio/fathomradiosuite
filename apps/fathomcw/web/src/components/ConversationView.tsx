import type { Over } from "../conversation"

/** Both sides of a contact, one turn below the other. */
export function ConversationView({ overs, clock }: { overs: Over[]; clock: (ms: number) => string }) {
  return (
    <ol aria-label="Conversation" className="flex max-h-72 flex-col gap-1 overflow-auto rounded-md border border-line bg-panel p-3 text-sm">
      {overs.map((over) => (
        <li key={`${over.atMs} ${over.rfHz}`} className="flex gap-3">
          <span className="shrink-0 font-mono text-xs text-muted">{clock(over.atMs)}</span>
          <span className={`w-24 shrink-0 font-mono ${over.sure ? "text-amber" : "text-muted"}`} title={over.sure ? undefined : "It did not sign. By the turns it was this one"}>{over.from || "unknown"}{over.from && !over.sure ? "?" : ""}</span>
          <span className="min-w-0 break-words font-mono">{over.text}</span>
        </li>
      ))}
    </ol>
  )
}
