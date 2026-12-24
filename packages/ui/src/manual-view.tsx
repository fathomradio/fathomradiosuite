import { useEffect, useMemo, useRef, useState, type RefObject } from "react"

import { Button } from "./button"
import { cn } from "./cn"
import { findIn, type Article, type Block, type Inline } from "./manual.ts"

type Place = { article: string | null; top: number }

function readPlace(key: string, all: readonly Article[]): Place {
  try {
    const v = JSON.parse(localStorage.getItem(key) ?? "null") as Partial<Place> | null
    if (v && all.some((a) => a.id === v.article)) return { article: v.article!, top: Number(v.top) || 0 }
  } catch { /* unreadable: the list of articles */ }
  return { article: null, top: 0 }
}

/** Articles with a search. Opens where the reader stopped, which is kept under `storageKey`. */
export function Manual({ articles, storageKey }: { articles: readonly Article[]; storageKey: string }) {
  const [place, setPlace] = useState(() => readPlace(storageKey, articles))
  useEffect(() => localStorage.setItem(storageKey, JSON.stringify(place)), [storageKey, place])
  const [query, setQuery] = useState("")
  const hits = useMemo(() => findIn(articles, query), [articles, query])
  const article = articles.find((a) => a.id === place.article)
  const text: RefObject<HTMLDivElement | null> = useRef(null)
  const top = useRef(place.top)
  top.current = place.top
  // A dialog may show the text only later, and what is hidden cannot scroll.
  useEffect(() => {
    const el = text.current
    if (!el) return
    let seen = false
    const watch = new ResizeObserver(() => {
      const shown = el.clientHeight > 0
      if (shown && !seen) el.scrollTop = top.current
      seen = shown
    })
    watch.observe(el)
    return () => watch.disconnect()
  }, [article])
  if (article) {
    return (
      <div className="flex flex-col gap-3 text-sm">
        <div className="flex flex-wrap items-center gap-2">
          <Button size="sm" variant="ghost" onClick={() => setPlace({ article: null, top: 0 })}>All articles</Button>
          <h3 className="font-medium">{article.title}</h3>
        </div>
        <div ref={text} tabIndex={0} role="region" aria-label={article.title} className="flex max-h-[60vh] flex-col gap-3 overflow-y-auto *:shrink-0 pr-2 leading-relaxed" onScroll={(e) => {
          // Closing the dialog scrolls to the start, which is not the reader's doing.
          if (e.currentTarget.clientHeight) setPlace({ article: article.id, top: Math.round(e.currentTarget.scrollTop) })
        }}>
          {article.blocks.map((b, i) => <Shown key={i} block={b} />)}
        </div>
      </div>
    )
  }
  return (
    <div className="flex flex-col gap-3 text-sm">
      <input type="search" aria-label="Search the manual" placeholder="Search the manual" autoFocus className="h-8 rounded-md border border-line bg-panel px-2 text-ink placeholder:text-muted" value={query} onChange={(e) => setQuery(e.target.value)} />
      <ul aria-label="Articles" className="flex max-h-[55vh] flex-col overflow-y-auto">
        {hits.map(({ article: a, around }) => (
          <li key={a.id}>
            <button type="button" className="w-full rounded px-2 py-1 text-left hover:bg-line/40 focus-visible:outline-2" onClick={() => setPlace({ article: a.id, top: 0 })}>
              {a.title}{around && <span className="block text-xs text-muted">{around}</span>}
            </button>
          </li>
        ))}
      </ul>
      {!hits.length && <p className="text-muted">No article has all of these words.</p>}
    </div>
  )
}

const Words = ({ parts }: { parts: Inline[] }) => parts.map((p, i) => p.kind === "code" ? <code key={i} className="rounded bg-line/40 px-1 font-mono text-xs">{p.text}</code> : p.kind === "strong" ? <strong key={i} className="font-medium">{p.text}</strong> : p.text)

function Shown({ block }: { block: Block }) {
  if (block.kind === "h3") return <h4 className="mt-2 font-medium"><Words parts={block.text} /></h4>
  if (block.kind === "p") return <p><Words parts={block.text} /></p>
  if (block.kind === "code") return <pre className="overflow-x-auto rounded border border-line p-2 font-mono text-xs">{block.text}</pre>
  if (block.kind === "table") {
    return (
      <div className="overflow-x-auto">
        <table className="text-left"><thead><tr>{block.head.map((c, i) => <th key={i} className="border-b border-line py-1 pr-4 font-medium"><Words parts={c} /></th>)}</tr></thead>
          <tbody>{block.rows.map((r, i) => <tr key={i}>{r.map((c, j) => <td key={j} className="border-b border-line py-1 pr-4 align-top"><Words parts={c} /></td>)}</tr>)}</tbody></table>
      </div>
    )
  }
  const List = block.ordered ? "ol" : "ul"
  return <List className={cn("flex flex-col gap-1 pl-5", block.ordered ? "list-decimal" : "list-disc")}>{block.items.map((i, n) => <li key={n} className={cn(i.deep && "ml-5")}><Words parts={i.text} /></li>)}</List>
}
