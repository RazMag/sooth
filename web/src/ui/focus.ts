import { tick } from "svelte";

/** To what the page is about, which is marked with `data-title`, or its heading. */
export function focusTitle() {
  const title = document.querySelector<HTMLElement>("main [data-title]") ?? document.querySelector<HTMLElement>("main h1");
  title?.setAttribute("tabindex", "-1");
  title?.focus({ preventScroll: true });
}

/** For something that can go away while it has the focus. It would be nowhere then. */
export function keepFocus(element: HTMLElement) {
  let had = false;
  const look = () => (had = element.contains(document.activeElement));
  look();
  document.addEventListener("focusin", look);
  return async () => {
    document.removeEventListener("focusin", look);
    await tick();
    const lost = !document.activeElement || document.activeElement === document.body;
    if (had && lost) focusTitle();
  };
}
