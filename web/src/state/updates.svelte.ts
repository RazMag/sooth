import { imageUpdates } from "../api/client.ts";
import type { ImageUpdates } from "../api/types.ts";

export interface Known {
  updates?: ImageUpdates;
  /** Why it isn't newer. */
  failed?: Error;
}

/** How soon to ask again while something is going on. */
const SOON = 2_000;

/** What is known about new images on each machine, for as long as a page shows it. */
export class Updates {
  /** By machine. Replaced, never changed in place. */
  all = $state.raw<Record<string, Known>>({});
  readonly #asked = new Map<string, number>();
  readonly #soon = new Map<string, ReturnType<typeof setTimeout>>();
  #over = false;

  /** The server answers at once with what it has. If it says that it's still asking, this goes on by itself. */
  async load(machine: string): Promise<void> {
    clearTimeout(this.#soon.get(machine));
    const mine = (this.#asked.get(machine) ?? 0) + 1;
    this.#asked.set(machine, mine);
    let known: Known;
    try {
      known = { updates: await imageUpdates(machine) };
    } catch (e) {
      known = { updates: this.all[machine]?.updates, failed: e as Error };
    }
    if (this.#over || this.#asked.get(machine) !== mine) return;
    this.all = { ...this.all, [machine]: known };
    if (!known.failed && (known.updates!.checking || known.updates!.running)) {
      this.#soon.set(machine, setTimeout(() => void this.load(machine), SOON));
    }
  }

  stop() {
    this.#over = true;
    for (const timer of this.#soon.values()) clearTimeout(timer);
  }
}
