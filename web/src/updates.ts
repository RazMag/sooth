// What a container follows, and what podman's own updates did. No Svelte here.

import type { ContainerImage, ImagePage, ImageUpdate, ImageUpdates, Machine, Series, SwitchStep, Unit, UpdateDone, Upgrade } from "./api/types.ts";

/** `stuck` has a tag for one version though there is one that moves on, `manual` one that moves
 *  on but no updates, `auto` gets them by itself. */
export type Group = "stuck" | "manual" | "auto" | "other";

export interface Following {
  group: Group;
  /** What it could have instead, narrowest first. */
  follow: Series[];
  /** What else there is to say. */
  note?: string;
  /** An error, to be shown as it is. */
  problem?: string;
}

/** `postgres` and `16` for `docker.io/library/postgres:16`. */
export function shortImage(image: string): { name: string; tag: string | null } {
  const last = image.slice(image.lastIndexOf("/") + 1);
  const [named, digest] = last.split("@") as [string, string?];
  const [name, tag] = named.split(":") as [string, string?];
  return { name, tag: tag ?? (digest ? null : "latest") };
}

/** `updates` is missing if the machine hasn't said anything so far. */
export function following(unit: Unit, updates?: ImageUpdates): Following {
  const other = (note: string): Following => ({ group: "other", follow: [], note });
  const { runs, autoUpdate } = unit;
  if (unit.syncs !== null) return other("Each sync downloads its newest version by itself.");
  if (!runs) return other("Its files don't say which image it runs.");
  if (runs.includes("@")) return other("It has one image for good, by its digest.");
  if (!unit.imageFrom || runs.startsWith("localhost/")) return other("Its image is made on the machine.");
  if (/[$%]/.test(runs) && !autoUpdate) return other("A variable decides which image it gets.");
  const tag = shortImage(runs).tag!;
  const known = updates?.tags.find(({ file }) => file === unit.file);
  if (known && known.follow.length > 0) {
    const note = autoUpdate ? `Updates are on, but they only bring new builds of ${tag}.` : undefined;
    return { group: "stuck", follow: known.follow, note };
  }
  const latest = tag === "latest" ? "This tag brings new major versions too, which can need work by hand." : undefined;
  if (autoUpdate) {
    const local = autoUpdate === "local" ? "Podman takes only images that are on the machine already." : undefined;
    const fixed = known && !known.moves && !known.problem ? `${tag} is one version, so only new builds of it arrive.` : undefined;
    return { group: "auto", follow: [], note: local ?? latest ?? fixed };
  }
  if (!/\d/.test(tag) || known?.moves) return { group: "manual", follow: [], note: latest };
  if (known?.problem) return { ...other("Sooth can't tell which versions there are."), problem: known.problem };
  if (known) return other("Its registry has no tag that moves on from this one.");
  return other(updates && !updates.checking ? "Sooth can't tell whether this tag moves on." : "Not known yet.");
}

/** Those podman went back to the old image of, or couldn't update, unless something has been done about it since. */
export function unwell({ units }: Machine, { last }: ImageUpdates): { unit: Unit; done: UpdateDone }[] {
  return (last?.updates ?? []).flatMap(({ file, image, done }) => {
    const unit = units.find((unit) => unit.file === file);
    return unit?.autoUpdate && unit.runs === image && (done === "rolledBack" || done === "failed") ? { unit, done } : [];
  });
}

const count = (updates: ImageUpdate[], done: UpdateDone) => updates.filter((update) => update.done === done).length;

/** What a run came to. */
export function summary(updates: ImageUpdate[]): string {
  const parts = ([["updated", "updated"], ["rolledBack", "went back"], ["failed", "failed"]] as const)
    .map(([done, word]) => [count(updates, done), word] as const)
    .filter(([number]) => number > 0)
    .map(([number, word]) => `${number} ${word}`);
  return parts.join(", ") || "Nothing new";
}

/** Those the next run would update. */
export const waiting = ({ units }: Machine, updates: ImageUpdates): ImageUpdate[] =>
  updates.waiting.filter(({ file, image, done }) => {
    const unit = units.find((unit) => unit.file === file);
    return done === "waiting" && (!unit || (unit.autoUpdate !== null && unit.runs === image));
  });

/** A container that there is a later version for. */
export interface Outdated {
  machine: Machine;
  unit: Unit;
  /** What it has now, which can be older than its tag. */
  image?: ContainerImage;
  upgrades: Upgrade[];
}

/** The same step for all that have an image, on any machine. */
export interface Decision {
  key: string;
  /** With its registry. */
  image: string;
  page?: ImagePage;
  /** The latest first. */
  upgrades: Upgrade[];
  containers: Outdated[];
}

/** What there is to decide: which containers could get a version that their tag doesn't bring. */
export function decisions(machines: Machine[], known: (id: string) => ImageUpdates | undefined): Decision[] {
  const all = new Map<string, Decision>();
  for (const machine of machines) {
    const updates = known(machine.id);
    for (const { file, image, upgrades } of updates?.tags ?? []) {
      const unit = machine.units.find((unit) => unit.file === file);
      // The tag has been changed since.
      if (!unit?.runs || upgrades.length === 0 || !isOf(unit.runs, image)) continue;
      // Those built in another way go to another version, such as `18-alpine`.
      const key = `${image}:${upgrades[0]!.newest}`;
      const decision = all.get(key) ?? { key, image, upgrades: [], containers: [] };
      all.set(key, decision);
      const now = updates!.images.find((one) => one.file === file);
      if (now?.page && !decision.page?.releases) decision.page = now.page;
      decision.containers.push({ machine, unit, image: now, upgrades });
      const more = upgrades.filter(({ tag }) => !decision.upgrades.some((one) => one.tag === tag));
      decision.upgrades = [...decision.upgrades, ...more];
    }
  }
  return [...all.values()].sort((a, b) => a.image.localeCompare(b.image) || a.key.localeCompare(b.key));
}

/** Whether `runs`, which can leave out the registry, is of this image. */
const isOf = (runs: string, image: string) => {
  const name = runs.replace(/:[^:/]*$/, "");
  return image === name || image.endsWith(`/${name}`);
};

/** `18`, or `18 (now 18.1)` if the tag moves on. */
export const described = ({ tag, newest }: Upgrade) => (tag === newest ? tag : `${tag} (now ${newest})`);

/** Which version a container has. */
export function version({ state }: Unit, image: ContainerImage | undefined, checking: boolean): string | undefined {
  if (!image || state?.active !== "active") return undefined;
  return image.version ? `runs ${image.version}` : checking ? undefined : "version unknown";
}

export const STEPS: Record<SwitchStep, string> = {
  downloading: "Downloading",
  backingUp: "Backing up",
  saving: "Saving",
  restarting: "Restarting",
  done: "Switched",
};
