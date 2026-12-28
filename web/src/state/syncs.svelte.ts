import { machineSyncs, runSync } from "../api/client.ts";
import type { GitSync } from "../api/types.ts";

export interface Known {
  syncs?: GitSync[];
  /** Why it isn't newer. */
  failed?: Error;
}

/** What is known of the syncs of each machine, for as long as a page shows it. Nothing
 *  tells sooth how one went, so it's asked again: see `newsOf` in pages/machines/syncs.ts. */
export class Syncs {
  /** By machine. Replaced, never changed in place. */
  all = $state.raw<Record<string, Known>>({});
  readonly #asked = new Map<string, number>();

  /** Gives what this look found, also if a later one was quicker. */
  async load(machine: string): Promise<GitSync[]> {
    const mine = (this.#asked.get(machine) ?? 0) + 1;
    this.#asked.set(machine, mine);
    let known: Known;
    try {
      known = { syncs: await machineSyncs(machine) };
    } catch (e) {
      known = { syncs: this.all[machine]?.syncs, failed: e as Error };
    }
    if (this.#asked.get(machine) === mine) this.all = { ...this.all, [machine]: known };
    return known.syncs ?? [];
  }
}

/** Those that someone has asked for here. Goes on while other pages are looked at. */
class Runs {
  /** By machine and file: under way, or why it couldn't begin. */
  all = $state.raw<Record<string, "busy" | Error | undefined>>({});

  of(machine: string, file: string): "busy" | Error | undefined {
    return this.all[`${machine}/${file}`];
  }

  async start(machine: string, file: string): Promise<void> {
    const key = `${machine}/${file}`;
    if (this.all[key] === "busy") return;
    this.all = { ...this.all, [key]: "busy" };
    let problem: Error | undefined;
    try {
      await runSync(machine, file);
    } catch (e) {
      problem = e as Error;
    }
    this.all = { ...this.all, [key]: problem };
  }

  forget() {
    this.all = {};
  }
}

export const syncRuns = new Runs();
