import type { Machine, Unit } from "../../api/types.ts";
import { apps, nameOf } from "../../status.ts";

export interface Folder {
  key: string;
  /** Empty for the quadlet folder itself. */
  name: string;
  machine: Machine;
  units: Unit[];
}

const text = new Intl.Collator("en", { numeric: true });

/** The containers of all machines by folder. Those in none come last. */
export function folders(machines: Machine[]): Folder[] {
  const all = machines.flatMap((machine) => {
    const byName = Map.groupBy(apps(machine), (unit) => unit.folder);
    return [...byName].map(([name, units]) => ({
      key: `${machine.id}/${name}`,
      name,
      machine,
      units: units.toSorted((a, b) => text.compare(nameOf(a.file), nameOf(b.file))),
    }));
  });
  return all.sort(
    (a, b) =>
      Number(a.name === "") - Number(b.name === "") ||
      text.compare(a.name, b.name) ||
      text.compare(a.machine.id, b.machine.id),
  );
}
