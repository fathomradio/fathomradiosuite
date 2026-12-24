// Which of several radios FathomCW uses: where it sends, and where its spots
// and picked contacts go. Only in the desktop app. A listener is told with
// --station.
import type { RadioChoices } from "@fathom/ui"

import { tauriInvoke } from "./rig-client"

export async function lookAtRadios(): Promise<RadioChoices> {
  const invoke = tauriInvoke()
  return invoke ? ((await invoke("radios_look")) as RadioChoices) : { chosen: null, radios: [], problem: null }
}

export async function chooseRadio(name: string | null) {
  await tauriInvoke()?.("radios_choose", { name })
}
