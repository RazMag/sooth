// A repository can bring folders to several machines. These are the words for that.

import type { GitTarget } from "../../api/types.ts";
import type { Way } from "../../state/commits.svelte.ts";

/** `box, laptop and vps` */
export const list = (names: string[]): string =>
  names.length < 2 ? names.join("") : `${names.slice(0, -1).join(", ")} and ${names.at(-1)}`;

/** The machine is enough, unless there are two folders on it. */
export function nameIn(target: GitTarget, all: GitTarget[]): string {
  const same = all.filter(({ machine }) => machine === target.machine);
  return same.length > 1 ? `${target.folder} on ${target.machine}` : target.machine;
}

/** What happens to the file. */
export type Done = "changed" | "deleted" | "moved" | "switched";

/** Who gets a change too. `at` is where it's made. Undefined if nobody does. */
export function alsoFor(shared: GitTarget[], at: string, done: Done): string | undefined {
  if (shared.length === 0) return undefined;
  const all = [{ machine: at, sync: "", folder: "" }, ...shared];
  const names = shared.map((one) => nameIn(one, all));
  return `${list(names)} ${names.length === 1 ? "gets" : "get"} this file from the same repository, so it's ${done} there too.`;
}

/** How far a commit is, for all where nothing is wrong. The first is where it was made. */
export function progress(targets: GitTarget[], wayOf: (target: GitTarget) => Way | undefined): string {
  const by = (state: Way["state"]) => targets.filter((one) => (wayOf(one)?.state ?? "busy") === state).map((one) => nameIn(one, targets));
  const [there, busy, away, waiting] = [by("there"), by("busy"), by("away"), by("waits")];
  const has = (names: string[]) => (names.length === 1 ? "has" : "have");
  const lacks = (names: string[]) => (names.length === 1 ? "doesn't" : "don't");
  return [
    there.length > 0 && `${list(there)} ${has(there)} it.`,
    busy.length > 0 && `${list(busy)} ${busy.length === 1 ? "is" : "are"} getting it…`,
    away.length > 0 && `${list(away)} ${away.length === 1 ? "is" : "are"} offline and ${lacks(away)} have it yet.`,
    waiting.length > 0 && `${list(waiting)} ${lacks(waiting)} have it yet: press Sync now there, because no timer does it.`,
  ]
    .filter(Boolean)
    .join(" ");
}

export interface CommitProblem {
  /** The machines have the commit, or refuse it. If not, sooth couldn't find out. */
  known: boolean;
  text: string;
  names: string[];
  machines: string[];
}

/** What went wrong with a commit. Machines that say the same are told of once. */
export function problems(targets: GitTarget[], wayOf: (target: GitTarget) => Way | undefined): CommitProblem[] {
  const all: CommitProblem[] = [];
  for (const target of targets) {
    const way = wayOf(target);
    if (way?.state !== "failed" && way?.state !== "unknown") continue;
    const known = way.state === "failed";
    const text = way.state === "failed" ? way.failure.reason : way.problem.message;
    let same = all.find((one) => one.known === known && one.text === text);
    if (!same) all.push((same = { known, text, names: [], machines: [] }));
    same.names.push(nameIn(target, targets));
    if (!same.machines.includes(target.machine)) same.machines.push(target.machine);
  }
  return all;
}
