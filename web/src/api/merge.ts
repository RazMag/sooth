import type { Machine, Update } from "./types.ts";

/** The machine after an update, or null if that belongs to another state. */
export function merge(machine: Machine, update: Update): Machine | null {
  if (update.since !== machine.rev) return null;
  const units = new Map(machine.units.map((unit) => [unit.file, unit]));
  for (const file of update.removed) units.delete(file);
  for (const unit of update.units) units.set(unit.file, unit);
  return {
    ...machine,
    rev: update.rev,
    link: update.link ?? machine.link,
    facts: update.facts ?? machine.facts,
    folder: update.folder ?? machine.folder,
    supplies: update.supplies ?? machine.supplies,
    units: [...units.values()],
  };
}
