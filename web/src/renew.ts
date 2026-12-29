// Getting the newest build of an image now, in words. No Svelte here.

import type { RenewStep, Unit } from "./api/types.ts";

const VARIABLE = "A variable decides which image it gets.";

/** Why there is nothing to download for a unit. */
export function whyNotRenew({ kind, runs, imageFrom, syncs }: Unit): string | undefined {
  if (kind !== "container") return "Only containers get new images.";
  if (syncs !== null) return "Each sync downloads its newest version by itself.";
  if (!runs) return "Its files don't say which image it runs.";
  if (!imageFrom || runs.startsWith("localhost/")) return "Its image is made on the machine.";
  if (runs.includes("@")) return "It has one image for good, by its digest.";
  if (/[$%]/.test(runs)) return VARIABLE;
  return undefined;
}

/** Podman can still update such a one by itself, because it knows the variable. */
export const isFilledIn = (why: string | undefined) => why === VARIABLE;

/** While it's on the way, and how it ended. */
export const RENEW: Record<RenewStep, string> = {
  downloading: "Downloading its image…",
  restarting: "Restarting with the new image…",
  updated: "Restarted with a new image",
  ready: "There is a new image, which it gets when it starts",
  nothingNew: "It has the newest image already",
};

export const isOver = (step: RenewStep | undefined) => step === "updated" || step === "ready" || step === "nothingNew";

/** How far several of them are. */
export function progress(steps: (RenewStep | "failed" | undefined)[], over: boolean): string {
  const count = (step: RenewStep | "failed") => steps.filter((one) => one === step).length;
  const done = steps.filter((step) => step === "failed" || isOver(step)).length;
  if (!over) return `Updating… ${done} of ${steps.length} done`;
  const parts = [
    [count("updated"), "updated"],
    [count("ready"), "updated at the next start"],
    [count("nothingNew"), "had the newest image"],
    [count("failed"), "failed"],
  ] as const;
  return parts.filter(([number]) => number > 0).map(([number, word]) => `${number} ${word}`).join(", ");
}
