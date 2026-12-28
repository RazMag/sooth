import { SvelteMap } from "svelte/reactivity";
import { Problem, switchImages } from "../api/client.ts";
import type { Switch, SwitchStep } from "../api/types.ts";

export interface Progress {
  machine: string;
  file: string;
  /** Not begun if there is none: another one on that machine comes first. */
  step?: SwitchStep;
  problem?: Error;
  /** The volumes that are backed up first. */
  backup: string[];
}

/** Containers that get another version together. */
export interface Batch {
  id: number;
  /** `postgres 18` */
  title: string;
  all: SvelteMap<string, Progress>;
  over: boolean;
  /** Why some of them aren't heard of any more. */
  problem?: Error;
}

/** Goes on while other pages are looked at, because an image can take minutes. */
class Switching {
  batches = $state<Batch[]>([]);
  #next = 0;

  async start(title: string, switches: Switch[]) {
    const keyOf = ({ machine, file }: { machine: string; file: string }) => `${machine}/${file}`;
    const all = new SvelteMap<string, Progress>(switches.map((one) => [keyOf(one), { machine: one.machine, file: one.file, backup: one.backup }]));
    const batch: Batch = $state({ id: this.#next++, title, all, over: false });
    this.batches = [batch, ...this.batches];
    try {
      for await (const { machine, file, step, problem } of switchImages(switches)) {
        const failed = problem ? new Problem(problem.code, problem.message) : undefined;
        const key = keyOf({ machine, file });
        all.set(key, { ...all.get(key)!, step, problem: failed });
      }
      if ([...all.values()].some(({ step, problem }) => step !== "done" && !problem)) {
        batch.problem = new Problem("noAnswer", "The connection to sooth was lost. What was begun is still carried out.");
      }
    } catch (e) {
      batch.problem = e as Error;
    }
    batch.over = true;
  }

  dismiss(id: number) {
    this.batches = this.batches.filter((batch) => batch.id !== id);
  }

  /** Whether something is being done with this container. */
  has(machine: string, file: string): boolean {
    return this.batches.some(({ over, all }) => !over && all.has(`${machine}/${file}`));
  }

  forget() {
    this.batches = [];
  }
}

export const switching = new Switching();
