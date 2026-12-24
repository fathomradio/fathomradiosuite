// The manual inside an app: its README, read as articles, so that it works
// without a network and matches the version. Only the few forms of Markdown
// that the READMEs use are known here. No DOM.

export type Inline = { kind: "text" | "code" | "strong"; text: string }
export type Block =
  | { kind: "p"; text: Inline[] }
  | { kind: "h3"; text: Inline[] }
  | { kind: "list"; ordered: boolean; items: { deep: boolean; text: Inline[] }[] }
  | { kind: "table"; head: Inline[][]; rows: Inline[][][] }
  | { kind: "code"; text: string }
export type Article = { id: string; title: string; blocks: Block[]; /** All its words, for the search. */ plain: string }

/** Links keep their words. */
export function inline(text: string): Inline[] {
  const out: Inline[] = []
  const add = (kind: Inline["kind"], t: string) => { if (t) out.push({ kind, text: t }) }
  let from = 0
  const linked = text.replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
  for (const m of linked.matchAll(/`([^`]+)`|\*\*([^*]+)\*\*/g)) {
    add("text", linked.slice(from, m.index))
    add(m[1] ? "code" : "strong", m[1] ?? m[2]!)
    from = m.index + m[0].length
  }
  add("text", linked.slice(from))
  return out
}

const cells = (line: string) => line.trim().replace(/^\||\|$/g, "").split("|").map((c) => inline(c.trim()))
const ITEM = /^( *)(?:-|\d+\.) +(.*)$/

function blocksOf(lines: string[]): Block[] {
  const blocks: Block[] = []
  let at = 0
  while (at < lines.length) {
    const line = lines[at]!
    if (!line.trim()) at++
    else if (line.startsWith("```")) {
      const end = lines.indexOf("```", at + 1)
      const stop = end < 0 ? lines.length : end
      blocks.push({ kind: "code", text: lines.slice(at + 1, stop).join("\n") })
      at = stop + 1
    } else if (line.startsWith("### ")) {
      blocks.push({ kind: "h3", text: inline(line.slice(4)) })
      at++
    } else if (line.startsWith("|")) {
      const rows: Inline[][][] = []
      for (; lines[at]?.startsWith("|"); at++) if (!/^\|[\s|:-]+$/.test(lines[at]!)) rows.push(cells(lines[at]!))
      blocks.push({ kind: "table", head: rows[0] ?? [], rows: rows.slice(1) })
    } else if (ITEM.test(line)) {
      const items: { deep: boolean; text: string }[] = []
      const ordered = /^ *\d/.test(line)
      for (; at < lines.length && (ITEM.test(lines[at]!) || /^ +\S/.test(lines[at]!)); at++) {
        const item = ITEM.exec(lines[at]!)
        if (item) items.push({ deep: item[1] !== "", text: item[2]! })
        else items.at(-1)!.text += ` ${lines[at]!.trim()}`
      }
      blocks.push({ kind: "list", ordered, items: items.map((i) => ({ deep: i.deep, text: inline(i.text) })) })
    } else {
      const from = at
      while (at < lines.length && lines[at]!.trim() && !/^(```|### |\|)/.test(lines[at]!) && !ITEM.test(lines[at]!)) at++
      blocks.push({ kind: "p", text: inline(lines.slice(from, at).map((l) => l.trim()).join(" ")) })
    }
  }
  return blocks
}

const words = (parts: Inline[]) => parts.map((p) => p.text).join("")
const plainOf = (b: Block): string =>
  b.kind === "code" ? b.text
    : b.kind === "list" ? b.items.map((i) => words(i.text)).join(" ")
      : b.kind === "table" ? [b.head, ...b.rows].flat().map(words).join(" ")
        : words(b.text)

/** The articles, one for each `##`, without the titles in `leftOut`, such as those for people who build the app. */
export function articles(markdown: string, leftOut: readonly string[] = []): Article[] {
  const found: { title: string; lines: string[] }[] = []
  let fenced = false
  for (const line of markdown.replaceAll("\r\n", "\n").split("\n")) {
    if (line.startsWith("```")) fenced = !fenced
    if (!fenced && line.startsWith("## ")) found.push({ title: line.slice(3).trim(), lines: [] })
    else found.at(-1)?.lines.push(line)
  }
  return found.filter((a) => !leftOut.includes(a.title)).map((a) => {
    const blocks = blocksOf(a.lines)
    return { id: a.title.toLowerCase().replace(/[^a-z0-9]+/g, "-"), title: a.title, blocks, plain: blocks.map(plainOf).join(" ") }
  })
}

export type Hit = { article: Article; /** The words around the first find, or empty for one in the title. */ around: string }

/** Articles that have every word, those with one in the title first. */
export function findIn(all: readonly Article[], query: string): Hit[] {
  const wanted = query.toLowerCase().split(/\s+/).filter(Boolean)
  if (!wanted.length) return all.map((article) => ({ article, around: "" }))
  const hits = all.flatMap((article) => {
    const [title, plain] = [article.title.toLowerCase(), article.plain.toLowerCase()]
    if (!wanted.every((w) => title.includes(w) || plain.includes(w))) return []
    const at = Math.min(...wanted.map((w) => plain.indexOf(w)).filter((n) => n >= 0))
    const from = Math.max(0, at - 40)
    const around = Number.isFinite(at) ? `${from > 0 ? "…" : ""}${article.plain.slice(from, at + 80).trim()}…` : ""
    return [{ article, around, titled: wanted.some((w) => title.includes(w)) }]
  })
  return hits.sort((a, b) => Number(b.titled) - Number(a.titled)).map(({ article, around }) => ({ article, around }))
}
