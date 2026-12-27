import { tick } from "svelte";
import { focusTitle } from "./focus.ts";

/** For a `<dialog>` that's only there while it's open. Afterwards the focus goes
 *  back to where it was, unless it has gone somewhere else, or to the page's title
 *  if there is nothing left to go back to. */
export function modal(dialog: HTMLDialogElement) {
  let before = document.activeElement;
  // The editor has its own document inside.
  while (before?.shadowRoot?.activeElement) before = before.shadowRoot.activeElement;
  dialog.showModal();
  return async () => {
    await tick();
    const free = !document.activeElement || document.activeElement === document.body;
    if (!free) return;
    if (before instanceof HTMLElement && before.isConnected && before !== document.body) before.focus({ preventScroll: true });
    else if (before !== document.body) focusTitle();
  };
}
