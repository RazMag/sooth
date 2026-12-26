import { MediaQuery } from "svelte/reactivity";

const from = (name: string) => {
  const width = getComputedStyle(document.documentElement).getPropertyValue(`--breakpoint-${name}`);
  return new MediaQuery(`min-width: ${width}`);
};
const mid = from("mid");
const wide = from("wide");

/** The breakpoints of tokens.css, for what classes can't do. */
export const screen = {
  get mid() {
    return mid.current;
  },
  get wide() {
    return wide.current;
  },
};
