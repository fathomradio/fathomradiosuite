import assert from "node:assert/strict"
import { readFileSync } from "node:fs"
import { test } from "node:test"

import { articles, findIn, inline } from "./manual.ts"

const all = articles(readFileSync(new URL("../README.md", import.meta.url), "utf8"))

test("the manual is the README without the parts for builders", () => {
  assert.ok(all.length > 20)
  assert.equal(new Set(all.map((a) => a.id)).size, all.length)
  for (const title of ["Building", "License", "Layout"]) assert.ok(!all.some((a) => a.title === title))
  for (const a of all) {
    assert.ok(a.blocks.length, a.title)
    // Nothing of the markup is left over.
    const said = a.blocks.filter((b) => b.kind !== "code").flatMap((b) => ("text" in b ? (b.text as { kind: string; text: string }[]) : b.kind === "list" ? b.items.flatMap((i) => i.text) : b.kind === "table" ? [b.head, ...b.rows].flat(2) : []))
    for (const s of said) if (s.kind !== "code") assert.doesNotMatch(s.text, /\*\*|`|\]\(|^#/, `${a.title}: ${s.text}`)
  }
})

test("text, lists, tables and code are told apart", () => {
  assert.deepEqual(inline("Press **Send** or `F1`, see [this](x.md)."), [
    { kind: "text", text: "Press " }, { kind: "strong", text: "Send" }, { kind: "text", text: " or " }, { kind: "code", text: "F1" }, { kind: "text", text: ", see this." },
  ])
  const [a] = articles("# T\nintro\n## One\nline\nmore\n- a\n  wrapped\n  - b\n1. c\n\n| x | y |\n| --- | --- |\n| 1 | 2 |\n```sh\n## not a title\n```\n### Sub\n")
  assert.deepEqual(a!.blocks.map((b) => b.kind), ["p", "list", "table", "code", "h3"])
  const list = a!.blocks[1]!
  assert.ok(list.kind === "list" && list.items[0]!.text[0]!.text === "a wrapped" && list.items[1]!.deep)
  const table = a!.blocks[2]!
  assert.ok(table.kind === "table" && table.head.length === 2 && table.rows.length === 1)
})

test("a search wants every word and puts titles first", () => {
  assert.equal(findIn(all, " ").length, all.length)
  assert.equal(findIn(all, "backup")[0]!.article.title, "Log files and backup")
  assert.match(findIn(all, "tqsl")[0]!.around, /tqsl/i)
  assert.deepEqual(findIn(all, "tqsl zzzz"), [])
})
