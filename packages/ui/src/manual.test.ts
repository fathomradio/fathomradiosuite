import assert from "node:assert/strict"
import { test } from "node:test"

import { articles, findIn, inline } from "./manual.ts"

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
  const all = articles("## Log files\nA copy of each contact.\n## Backup\nKeeps a copy elsewhere.\n## Building\nCompile it.\n", ["Building"])
  assert.deepEqual(all.map((a) => a.id), ["log-files", "backup"])
  assert.equal(findIn(all, " ").length, 2)
  assert.deepEqual(findIn(all, "copy").map((h) => h.article.id), ["log-files", "backup"])
  assert.deepEqual(findIn(all, "copy backup").map((h) => h.article.id), ["backup"])
  assert.match(findIn(all, "each")[0]!.around, /^A copy of each contact\./)
  assert.deepEqual(findIn(all, "copy compile"), [])
})
