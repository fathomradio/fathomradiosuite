import assert from "node:assert/strict"
import { test } from "node:test"

import { isSoftwareRenderer } from "./gl.ts"

test("Auto can fall back when WebGL2 probing fails and releases the temporary context", async (t) => {
  for (const failure of ["unavailable", "creation", "renderer", "release", "software"]) {
    await t.test(failure, async () => {
      // A fresh module models a new page with no cached probe result.
      const { probeGpu } = await import(`./gl.ts?case=${failure}`)
      let releases = 0
      const context = {
        getExtension(name: string) {
          if (name === "WEBGL_lose_context") return {
            loseContext() {
              releases++
              if (failure === "release") throw new Error("release denied")
            },
          }
          return null
        },
        getParameter() {
          if (failure === "renderer") throw new Error("renderer denied")
          return "llvmpipe"
        },
      }
      const original = Object.getOwnPropertyDescriptor(globalThis, "document")
      Object.defineProperty(globalThis, "document", { configurable: true, value: {
        createElement: () => ({
          getContext() {
            if (failure === "creation") throw new Error("creation denied")
            return failure === "unavailable" ? null : context
          },
        }),
      } })
      try {
        const result = probeGpu()
        if (failure === "software") assert.ok(isSoftwareRenderer(result.renderer))
        else if (failure === "unavailable") assert.equal(result.error, "no fast WebGL2")
        else assert.equal(result.error, "WebGL2 failed: " + failure + " denied")
        assert.equal(probeGpu(), result)
        assert.equal(releases, ["creation", "unavailable"].includes(failure) ? 0 : 1)
      } finally {
        if (original) Object.defineProperty(globalThis, "document", original)
        else Reflect.deleteProperty(globalThis, "document")
      }
    })
  }
})
