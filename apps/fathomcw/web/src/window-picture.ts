import { canPicture, type WindowPicture } from "@fathom/ui"

import { tauriInvoke } from "./rig-client"

/** The shell takes the picture and asks where to save it. Null in a browser. */
export const windowPicture: WindowPicture | null = canPicture()
  ? {
      take: async () => new Blob([(await tauriInvoke()!("window_picture")) as ArrayBuffer], { type: "image/png" }),
      save: async (name) => (await tauriInvoke()!("window_picture_save", { name })) as boolean,
    }
  : null
