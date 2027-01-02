import assert from "node:assert/strict"
import { test } from "node:test"

import { canCopy, keepRecording } from "./src/suite.ts"

test("a recording is handed over in parts and in order", async () => {
  const asked: string[] = []
  let bytes = 0
  const invoke = async (command: string, args?: unknown) => {
    asked.push(command)
    if (args instanceof Uint8Array) bytes += args.length
    return command === "recording_end" ? "/home/op/Downloads/a.wav" : null
  }
  const blob = new Blob([new Uint8Array((8 << 20) + 5)])
  const at = await keepRecording("a.wav", blob, { startMs: 1, seconds: 2, khz: 7025, iq: false }, invoke)
  assert.equal(at, "/home/op/Downloads/a.wav")
  assert.deepEqual(asked, ["recording_start", "recording_add", "recording_add", "recording_end"])
  assert.equal(bytes, blob.size)
})

test("only sound files can be copied here", () => {
  assert.ok(canCopy({ file: "/x/a.WAV" }) && !canCopy({ file: "/x/a.sigmf-data" }))
})
