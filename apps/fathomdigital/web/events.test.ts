import assert from "node:assert/strict"
import { test } from "node:test"

import type { StationEvent } from "./api.ts"
import { eventsShown, eventText } from "./events.ts"

const event = (kind: string, at_ms: number, more: Partial<StationEvent> = {}): StationEvent => ({ kind, at_ms, peer: null, name: "", ...more })

test("events are said in words, also those that a newer station knows", () => {
  assert.equal(eventText(event("activity_failed", 0, { peer: "fathom_logger", name: "2 contacts were refused" })), "FathomLogger: 2 contacts were refused")
  assert.equal(eventText(event("decoder_found", 0, { name: "Shack decoder" })), "Shack decoder was heard")
  assert.equal(eventText(event("other", 0)), "Something changed")
})

test("the list opens by itself for a problem that is not over or closed", () => {
  const lost = [event("app_joined", 30), event("radio_lost", 20), event("app_left", 10)]
  assert.equal(eventsShown(lost, "problems", 0).length, 3)
  assert.equal(eventsShown(lost, "problems", 20).length, 0)
  assert.equal(eventsShown([event("radio_back", 40), ...lost], "problems", 0).length, 0)
  assert.equal(eventsShown([event("app_left", 10)], "problems", 0).length, 0)
  assert.equal(eventsShown([event("app_left", 10)], "on", 99).length, 1)
  assert.equal(eventsShown(lost, "off", 0).length, 0)
  assert.equal(eventsShown(Array.from({ length: 20 }, (_, n) => event("app_left", 20 - n)), "on", 0).length, 6)
})
