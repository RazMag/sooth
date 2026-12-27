import { tick } from "svelte";

/** For a `<dialog>` that's only there while it's open. Afterwards the focus goes
 *  back to where it was, unless it has gone somewhere else. */
export function modal(dialog: HTMLDialogElement) {
  let before = document.activeElement;
  // The editor has its own document inside.
  while (before?.shadowRoot?.activeElement) before = before.shadowRoot.activeElement;
  dialog.showModal();
  return async () => {
    await tick();
    const free = !document.activeElement || document.activeElement === document.body;
    if (free && before instanceof HTMLElement && before.isConnected) before.focus({ preventScroll: true });
  };
}
