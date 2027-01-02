import assert from "node:assert/strict";
import { test } from "node:test";

import { profileFields } from "./api.ts";
import { previewBackend } from "./preview.ts";

test("the form starts from the stored profile", () => {
  assert.deepEqual(profileFields(null).place, { kind: "home" });
  assert.equal(profileFields(null).call, "");
  const f = profileFields({
    call: "N0CALL",
    grid: "FN31",
    powerW: 5,
    activity: "POTA US-9998,US-9997",
    operator: null,
    antenna: "EFHW",
    rig: null,
  });
  assert.deepEqual(
    {
      call: f.call,
      grid: f.grid,
      power: f.power,
      antenna: f.antenna,
      operator: f.operator,
      place: f.place,
    },
    {
      call: "N0CALL",
      grid: "FN31",
      power: "5",
      antenna: "EFHW",
      operator: "",
      place: { kind: "parks", refs: "US-9998,US-9997" },
    },
  );
  assert.deepEqual(
    profileFields({
      ...f,
      call: "N0CALL",
      powerW: null,
      activity: "SOTA W1/HA-001",
      grid: null,
      operator: null,
      antenna: null,
      rig: null,
    }).place,
    {
      kind: "summit",
      refs: "W1/HA-001",
    },
  );
});

test("the preview saves a profile and refuses an empty call", async () => {
  const backend = previewBackend();
  const edit = {
    ...profileFields(null),
    call: "n0call",
    grid: "fn31",
    place: { kind: "parks", refs: "us-9998" } as const,
  };
  const info = await backend.saveProfile(edit);
  assert.equal(info.profile?.call, "N0CALL");
  assert.equal(info.profile?.activity, "POTA US-9998");
  assert.equal((await backend.info()).profile?.grid, "FN31");
  await assert.rejects(
    backend.saveProfile({ ...edit, call: " " }),
    /callsign cannot be empty/,
  );
});
