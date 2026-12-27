// What Ctrl+K finds. No Svelte here.

import type { Action, Machine, Unit } from "../api/types.ts";
import { PAGES } from "../pages.ts";
import { KINDS, type Resource, RESOURCES, resources } from "../resources.ts";
import { allowed, APPS, nameOf } from "../status.ts";
import { STARTS } from "../templates.ts";

export type Target = { key: string; label: string } & (
  | { what: "page"; href: string }
  | { what: "machine"; id: string }
  | { what: "new" }
  | { what: "resource"; resource: Resource }
  | { what: "unit" | "logs"; machine: Machine; unit: Unit }
  | { what: Action; machine: Machine; unit: Unit }
);

export interface Found {
  targets: Target[];
  /** How many more there are. */
  more: number;
}

const DO: Record<Action | "logs", string> = { start: "Start", stop: "Stop", restart: "Restart", logs: "Logs of" };
const text = new Intl.Collator("en", { numeric: true });

/** How well it fits, the smallest best. Undefined if a word is nowhere. */
function rank(words: string[], label: string, more = ""): number | undefined {
  const [name, all] = [label.toLowerCase(), `${label} ${more}`.toLowerCase()];
  let sum = 0;
  for (const word of words) {
    const at = name.indexOf(word);
    if (at < 0 && !all.includes(word)) return undefined;
    // The whole name, its beginning, that of a part of it, inside it, elsewhere.
    sum += at < 0 ? 4 : name === word ? 0 : at === 0 ? 1 : /[^\p{L}\p{N}]/u.test(name[at - 1]!) ? 2 : 3;
  }
  return sum;
}

/** `live` says if anything can be done on a machine now. */
export function find(query: string, machines: Machine[], live: (machine: Machine) => boolean, most = 50): Found {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  const found: { target: Target; rank: number; order: number }[] = [];
  const add = (target: Target, order: number, by: number | undefined) => {
    if (by !== undefined) found.push({ target, order, rank: by });
  };

  // Nothing typed shows what there is: a few pages before a thousand containers.
  const [pages, news, ids] = words.length > 0 ? [5, 3, 4] : [-3, -2, -1];
  for (const { page, href, label } of PAGES) {
    add({ what: "page", key: page, label, href }, pages!, rank(words, label));
  }
  if (machines.some(live)) add({ what: "new", key: "new", label: "New quadlet" }, news!, rank(words, "New quadlet"));
  // Otherwise it would be the same as Apps.
  for (const { id } of machines.length > 1 ? machines : []) {
    add({ what: "machine", key: `machine ${id}`, label: id, id }, ids!, rank(words, id));
  }

  // Only when asked for: they aren't what most people look for.
  for (const kind of words.length > 0 ? KINDS : []) {
    for (const resource of resources(kind, machines)) {
      const { label, name, machine } = resource;
      // There is nothing to look for in one that podman picks.
      if (label) continue;
      const by = rank(words, name, `${RESOURCES[kind].one} ${machine.id}`);
      add({ what: "resource", key: `${kind} ${machine.id}/${name}`, label: name, resource }, 2, by);
    }
  }

  // What to do has to be asked for: `restart caddy`, or the beginning of it.
  const verb = (["restart", "start", "stop", "logs"] as const).find((verb) =>
    words.some((word) => word.length > 2 && verb.startsWith(word)),
  );
  const others = verb ? words.filter((word) => !(word.length > 2 && verb.startsWith(word))) : [];
  for (const machine of machines) {
    for (const unit of machine.units) {
      const name = nameOf(unit.file);
      const more = `${unit.file} ${unit.folder} ${unit.image ?? ""} ${machine.id}`;
      const app = APPS.includes(unit.kind);
      add({ what: "unit", key: `${machine.id}/${unit.file}`, label: name, machine, unit }, app ? 0 : 1, rank(words, name, more));
      if (!verb || others.length === 0 || !STARTS.includes(unit.kind) || !live(machine)) continue;
      if (verb !== "logs" && !allowed(unit.state).includes(verb)) continue;
      const target = { what: verb, key: `${verb} ${machine.id}/${unit.file}`, label: `${DO[verb]} ${name}`, machine, unit };
      add(target, 1, rank(others, name, more));
    }
  }
  found.sort((a, b) => a.rank - b.rank || a.order - b.order || (a.target.what === "page" ? 0 : text.compare(a.target.label, b.target.label)));
  return { targets: found.slice(0, most).map(({ target }) => target), more: Math.max(found.length - most, 0) };
}
