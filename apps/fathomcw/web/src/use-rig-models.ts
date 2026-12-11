import { useEffect, useState } from "react"
import { tauriInvoke } from "./rig-client"
import type { RigModel } from "./rig-models"

/** The installed Hamlib's radio list, from the desktop shell. Empty in a browser.
 * A new `reload` value reads it again (after another rigctld program is picked). */
export function useRigModels(reload = "") {
  const [list, setList] = useState<{ models: RigModel[]; source: string }>({ models: [], source: "" })
  useEffect(() => {
    const invoke = tauriInvoke()
    if (!invoke) return
    let live = true
    void (invoke("rig_models") as Promise<{ models: RigModel[]; source: string }>)
      .then((body) => {
        if (live && body && Array.isArray(body.models)) setList(body)
      })
      .catch(() => {})
    return () => {
      live = false
    }
  }, [reload])
  return list
}

