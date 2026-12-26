// Which units the list shows, and in which order. No Svelte here.

import type { Kind, Machine, Unit } from "../../api/types.ts";
import { APPS, isTrouble, nameOf } from "../../status.ts";

export type By = "folder" | "pod" | "machine";
export type Show = "containers" | "pods" | "volumes" | "networks" | "images" | "all";

export const SHOW: Record<Show, { label: string; one: string; kinds: Kind[] | null }> = {
  containers: { label: "Containers", one: "container", kinds: APPS },
  pods: { label: "Pods", one: "pod", kinds: ["pod"] },
  volumes: { label: "Volumes", one: "volume", kinds: ["volume"] },
  networks: { label: "Networks", one: "network", kinds: ["network"] },
  images: { label: "Images", one: "image", kinds: ["image", "build"] },
  all: { label: "All quadlets", one: "quadlet", kinds: null },
};

export interface Filter {
  /** Every word of it has to be somewhere. */
  q: string;
  /** Empty for all. */
  machine: string;
  show: Show;
  /** Only what is failed, restarting or not loaded. */
  trouble: boolean;
  by: By;
}

/** A unit and where it is. */
export interface Listed {
  machine: Machine;
  unit: Unit;
}

export interface Group {
  key: string;
  name: string;
  machine: Machine;
  /** The folder it's about. */
  folder?: string;
  /** The quadlet of the pod it's about. */
  pod?: Unit;
  units: Unit[];
}

export interface List {
  groups: Group[];
  /** How many there would be without the filter. */
  total: number;
  /** How many are in trouble, whether or not others are shown. */
  trouble: number;
}

const text = new Intl.Collator("en", { numeric: true });

export function list(machines: Machine[], filter: Filter): List {
  const words = filter.q.toLowerCase().split(/\s+/).filter(Boolean);
  const { kinds } = SHOW[filter.show];
  let [total, trouble] = [0, 0];
  const groups = machines.flatMap((machine) => {
    const ofKind = machine.units.filter((unit) => !kinds || kinds.includes(unit.kind));
    total += ofKind.length;
    if (filter.machine && machine.id !== filter.machine) return [];
    const units = ofKind.filter((unit) => {
      const about = `${unit.folder}/${unit.file} ${unit.image ?? ""} ${unit.pod ?? ""}`.toLowerCase();
      if (!words.every((word) => about.includes(word))) return false;
      const bad = isTrouble(machine, unit);
      if (bad) trouble++;
      return bad || !filter.trouble;
    });
    const found = group(machine, units, filter.by);
    // Nobody would find an empty folder otherwise, to use it or to remove it.
    if (filter.by !== "folder" || words.length > 0 || filter.trouble) return found;
    return [...found, ...machine.folder.empty.map((folder) => ({ ...ofFolder(machine, folder), last: false }))];
  });
  groups.sort(
    (a, b) =>
      Number(a.last) - Number(b.last) ||
      text.compare(a.name, b.name) ||
      text.compare(a.machine.id, b.machine.id),
  );
  return { groups, total, trouble };
}

const ofFolder = (machine: Machine, folder: string): Group => ({
  key: `folder:${machine.id}/${folder}`,
  name: folder,
  machine,
  folder,
  units: [],
});

/** Those in no folder or pod come last. */
function group(machine: Machine, units: Unit[], by: By): (Group & { last: boolean })[] {
  const keyOf = (unit: Unit) =>
    by === "folder" ? unit.folder : by === "machine" ? machine.id : unit.kind === "pod" ? unit.file : (unit.pod ?? "");
  return [...Map.groupBy(units, keyOf)].map(([key, members]) => ({
    key: `${by}:${machine.id}/${key}`,
    name: key ? (by === "pod" ? nameOf(key) : key) : by === "pod" ? "No pod" : "No folder",
    last: key === "",
    machine,
    folder: (by === "folder" && key) || undefined,
    pod: by === "pod" ? machine.units.find((unit) => unit.file === key) : undefined,
    units: members.sort((a, b) => text.compare(nameOf(a.file), nameOf(b.file)) || text.compare(a.kind, b.kind)),
  }));
}
