// What a machine sets for many quadlets at once. No Svelte here.

import type { Kind, MachineDefault, Unit } from "./api/types.ts";
import { KINDS, STARTS } from "./templates.ts";
import { names } from "./resources.ts";

type About = Pick<MachineDefault, "path" | "kind" | "beginning">;

const fileOf = (path: string) => path.split("/").at(-1)!;

/** Podman's name for a new one that is for all of a kind. */
export const defaultPath = (kind: Kind, name: string) => `${kind}.d/${name.trim().replace(/\.conf$/, "")}.conf`;

/** One of those that turn alerts on, as in `crates/host/src/alerts.rs`. */
export const ALERT = "50-sooth-alert.conf";
export const isAlert = ({ path }: Pick<MachineDefault, "path">) => /^[a-z]+\.d\/[^/]+$/.test(path) && path.endsWith(`/${ALERT}`);

/** Grouped by kind, and then in the order podman adds them. */
export function inOrder(all: MachineDefault[]): MachineDefault[] {
  const rank = ({ kind }: About) => KINDS.findIndex((one) => one.kind === kind);
  const key = ({ path }: About) => fileOf(path);
  return all.toSorted((a, b) => rank(a) - rank(b) || (key(a) < key(b) ? -1 : key(a) > key(b) ? 1 : 0));
}

/** `every container whose name begins with web-` */
export const audience = ({ kind, beginning }: About) =>
  beginning ? `every ${kind} whose name begins with ${beginning}` : `every ${kind}`;

/** Who gets it, and who would if another file didn't take its place. */
export function reach(units: Unit[], { path, kind, beginning }: About): { on: Unit[]; not: Unit[] } {
  const all = units.filter((unit) => unit.kind === kind && unit.file.startsWith(beginning));
  return { on: all.filter(({ dropIns }) => dropIns.includes(path)), not: all.filter(({ dropIns }) => !dropIns.includes(path)) };
}

export function reached(units: Unit[], about: About): string {
  const { on, not } = reach(units, about);
  if (on.length + not.length === 0) return "There is none so far.";
  const applies = on.length > 0 ? `Applies to ${names(on)}.` : "";
  const instead = not.length > 0 ? `Not to ${names(not)}: another ${fileOf(about.path)} takes its place there.` : "";
  return `${applies} ${instead}`.trim();
}

/** Why a restart does nothing for these. Undefined for those that run. */
export function later(kind: Kind): string | undefined {
  if (STARTS.includes(kind)) return undefined;
  if (kind === "image") return "It counts from the next time an image is pulled.";
  if (kind === "build") return "It counts from the next time an image is built.";
  return `It counts for new ${kind}s. Those that exist stay as they are.`;
}
