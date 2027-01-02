// Which of several radios FathomCW uses: where it sends, and where its spots
// and picked contacts go. Only in the desktop app. A listener is told with
// --station.
import type { RadioChoices, StationIdentity } from "@fathom/ui"

import { tauriInvoke } from "./rig-client"

export async function lookAtRadios(): Promise<RadioChoices> {
  const invoke = tauriInvoke()
  return invoke ? ((await invoke("radios_look")) as RadioChoices) : { chosen: null, radios: [], problem: null }
}

export async function chooseRadio(name: string | null) {
  await tauriInvoke()?.("radios_choose", { name })
}

/** What the operator wrote on the station panel. Null without a station. */
export async function stationIdentity(): Promise<StationIdentity | null> {
  const invoke = tauriInvoke()
  return invoke ? ((await invoke("station_identity")) as StationIdentity | null) : null
}
