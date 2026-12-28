import { backUp, machineBackups, Problem, restoreBackup } from "../api/client.ts";
import type { Backup, BackupEvent, Backups } from "../api/types.ts";
import type { Job } from "../backups.ts";

export interface Known {
  found?: Backups;
  /** Why it isn't newer. */
  failed?: Error;
}

/** What is being backed up and restored. Goes on while other pages are looked at. */
class Jobs {
  all = $state.raw<Job[]>([]);
  #next = 0;

  start(machine: string, volume: string) {
    void this.#follow({ machine, volume, what: "backUp" }, backUp(machine, [volume]));
  }

  restore(machine: string, { file, volume, at }: Backup, first: boolean) {
    void this.#follow({ machine, volume, what: "restore", from: at }, restoreBackup(machine, { file, first }));
  }

  async #follow(about: Pick<Job, "machine" | "volume" | "what" | "from">, events: AsyncGenerator<BackupEvent>) {
    const id = this.#next++;
    // The last one about the same volume is history now.
    const others = this.all.filter(({ machine, volume, over }) => !over || machine !== about.machine || volume !== about.volume);
    this.all = [{ ...about, id, stopped: false, over: false }, ...others];
    const change = (more: Partial<Job>) => (this.all = this.all.map((job) => (job.id === id ? { ...job, ...more } : job)));
    try {
      let done = false;
      for await (const { step, problem, after } of events) {
        done = step === "done";
        change({ step, ...(step === "stopping" && { stopped: true }) });
        if (problem) change({ problem: new Problem(problem.code, problem.message), after: after ?? undefined });
      }
      if (!done) change({ problem: new Problem("noAnswer", "The connection to sooth was lost."), after: "unknown" });
    } catch (e) {
      change({ problem: e as Error, after: "asBefore" });
    }
    change({ over: true });
  }

  /** The last one about this volume, if it wasn't dismissed. */
  of(machine: string, volume: string): Job | undefined {
    return this.all.find((job) => job.machine === machine && job.volume === volume);
  }

  dismiss(id: number) {
    this.all = this.all.filter((job) => job.id !== id);
  }

  forget() {
    this.all = [];
  }
}

export const jobs = new Jobs();

/** How soon to ask again while someone else backs up something. */
const SOON = 4_000;

/** Which backups there are on each machine, for as long as a page shows it. */
export class Copies {
  /** By machine. Replaced, never changed in place. */
  all = $state.raw<Record<string, Known>>({});
  readonly #asked = new Map<string, number>();
  readonly #soon = new Map<string, ReturnType<typeof setTimeout>>();
  #over = false;

  async load(machine: string): Promise<void> {
    clearTimeout(this.#soon.get(machine));
    const mine = (this.#asked.get(machine) ?? 0) + 1;
    this.#asked.set(machine, mine);
    let known: Known;
    try {
      known = { found: await machineBackups(machine) };
    } catch (e) {
      known = { found: this.all[machine]?.found, failed: e as Error };
    }
    if (this.#over || this.#asked.get(machine) !== mine) return;
    this.all = { ...this.all, [machine]: known };
    if (known.found?.running && !known.failed) {
      this.#soon.set(machine, setTimeout(() => void this.load(machine), SOON));
    }
  }

  stop() {
    this.#over = true;
    for (const timer of this.#soon.values()) clearTimeout(timer);
  }
}
