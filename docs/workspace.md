# Panels where the operator puts them

`@fathom/ui` has one workspace for the desktop apps. An app names its panels, draws each one, and keeps the operator's arrangement in its own storage.

```ts
import { panelSet } from "@fathom/ui/panels"

export const PANELS = panelSet("myapp.workspace", [
  { id: "waterfall", name: "Waterfall", place: "middle", shown: true },
  { id: "spots", name: "Spots", place: "right", shown: true },
])
```

- `PANELS.read(localStorage)` gives what was kept, with whatever cannot be used put right. A panel that is new since then is hidden at first.
- `WorkspaceView` draws the panels: on the left, in the middle, on the right, at the bottom, floating, or in a window of their own.
- `ArrangePanels` is the part for the settings: which panels are shown, and where.
- The workspace is off until the operator turns it on. `all.on` says so, and the app draws its usual page without it.

The operator pulls the heading of a panel to another part, and a blue box shows where it will stand. Escape leaves it where it was. The list of places in the heading does the same without a mouse.

## A window of its own

A panel in its own window can stand on another screen. It stays a part of the app's page, so it shows the same as before and needs no connection of its own. Its size and place are kept. When it is closed, the panel goes back into the page, and when the app closes, it closes too.

Most systems open a window only after a press, so after a start the page has a button **Open it**. Keys that the app takes everywhere work in it too, so Escape stops a transmission from there. What is typed into a field stays in the field, except Escape. When the window loses the keyboard, the page gets a `blur`, which has to end anything that a held key keeps going.

An app in Tauri has to allow these windows, with `on_new_window` of its window's builder. FathomLogger's `src-tauri/src/window.rs` is the example. It has to:

- open only `about:blank` with that ending, and refuse every other address;
- give the window a label of its own, which no capability names, so that it can ask the program for nothing;
- set the size and place from the address, `about:blank#x,y,width,height`, because Linux does not hand over the features. `x` and `y` are empty at first; the new window itself opens `about:blank` without the ending, or Linux loads the page again and shows nothing;
- not take the load of such a page for a reload of the app, where a reload ends sending;
- close these windows when the main window is gone;
- leave them out of the window state plugin.
