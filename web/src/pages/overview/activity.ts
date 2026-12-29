// What happened lately, in words. No Svelte here.

import type { Happened, Happening } from "../../api/types.ts";
import { nameOf, whyFailed } from "../../status.ts";

export interface Entry extends Happened {
  machine: string;
}

/** What is told in one line. */
export interface Told {
  key: string;
  at: number;
  /** One, or several to which the same happened at about the same time. */
  all: Entry[];
}

/** After a boot many start within a short time. */
const TOGETHER = 2 * 60_000;
/** Two are told one by one. */
const SEVERAL = 3;
const GROUPED: Happening[] = ["started", "stopped", "restarted", "updated"];

/** The newest first. */
export function told(entries: Entry[]): Told[] {
  const sorted = entries.toSorted((a, b) => b.at - a.at || a.name.localeCompare(b.name));
  const groups: Entry[][] = [];
  for (const entry of sorted) {
    const same = GROUPED.includes(entry.what)
      ? groups.findLast(([first]) => first!.at - entry.at <= TOGETHER && first!.what === entry.what && first!.machine === entry.machine)
      : undefined;
    // One that happened twice to the same isn't about many.
    if (same && !same.some(({ name }) => name === entry.name)) same.push(entry);
    else groups.push([entry]);
  }
  const lines = groups.flatMap((group) => (group.length >= SEVERAL ? [group] : group.map((entry) => [entry])));
  return lines
    .map((all) => ({ key: `${all[0]!.machine} ${all[0]!.what} ${all[0]!.name} ${all[0]!.at}`, at: all[0]!.at, all }))
    .sort((a, b) => b.at - a.at);
}

const times = (count: number) => (count === 1 ? "" : count === 2 ? " twice" : ` ${count} times`);

/** What goes behind the name, or behind "5 containers". */
export function what({ what, times: count, again, detail }: Happened, several = false): string {
  switch (what) {
    case "started":
      return `started${times(count)}`;
    case "stopped":
      return `${several ? "were" : "was"} stopped`;
    case "restarted":
      return `restarted${times(count)}`;
    case "finished":
      return `finished its work${times(count)}`;
    case "failed":
      return `failed${times(count)}${again ? " and was started again" : ""}`;
    case "updated":
      return several ? "were updated" : "was updated";
    case "wentBack":
      return "didn't work with a new image, so podman went back to the old one";
    case "synced":
      return detail ? `synced: ${detail}` : "synced";
  }
}

/** What there is to say about it besides. */
export function more({ what, detail }: Happened): string | undefined {
  if (!detail || what === "synced") return undefined;
  return what === "failed" ? whyFailed(detail) : detail;
}

export const named = ({ what, name }: Happened) => (what === "synced" ? name : nameOf(name));
