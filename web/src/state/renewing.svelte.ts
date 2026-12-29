import { SvelteMap } from "svelte/reactivity";
import { Problem, renewImages } from "../api/client.ts";
import type { RenewStep } from "../api/types.ts";
import { isOver } from "../renew.ts";
import { type UnitAddress, unitHref } from "../router.svelte.ts";

export interface Renewal {
  unit: UnitAddress;
  /** Not begun if there is none: another one on that machine comes first. */
  step?: RenewStep;
  problem?: Error;
}

/** Those that were asked for together. */
export interface Batch {
  units: UnitAddress[];
  over: boolean;
  /** Why some of them aren't heard of any more. */
  problem?: Error;
}

/** Containers that get the newest build of their image. Goes on while other pages are
 *  looked at, because an image can take minutes. */
class Renewing {
  /** The last time of each. */
  readonly #all = new SvelteMap<string, Renewal>();
  /** The last one of several. */
  batch = $state.raw<Batch>();

  of(unit: UnitAddress): Renewal | undefined {
    return this.#all.get(unitHref(unit));
  }

  busy(unit: UnitAddress): boolean {
    const one = this.of(unit);
    return !!one && !one.problem && !isOver(one.step);
  }

  dismiss(unit: UnitAddress) {
    this.#all.delete(unitHref(unit));
  }

  async start(units: UnitAddress[]) {
    for (const unit of units) this.#all.set(unitHref(unit), { unit });
    const batch: Batch = $state({ units, over: false });
    if (units.length > 1) this.batch = batch;
    let lost: Error | undefined;
    try {
      for await (const { machine, file, step, problem } of renewImages(units)) {
        const unit = { machine, file };
        this.#all.set(unitHref(unit), { unit, step, problem: problem ? new Problem(problem.code, problem.message) : undefined });
      }
      if (units.some((unit) => this.busy(unit))) {
        lost = new Problem("noAnswer", "The connection to sooth was lost. What was begun is still carried out.");
      }
    } catch (e) {
      lost = e as Error;
    }
    // Nobody knows how these went.
    for (const unit of units) {
      if (!this.busy(unit)) continue;
      if (units.length > 1) this.dismiss(unit);
      else this.#all.set(unitHref(unit), { ...this.of(unit)!, problem: lost });
    }
    batch.problem = lost;
    batch.over = true;
  }

  forget() {
    this.#all.clear();
    this.batch = undefined;
  }
}

export const renewing = new Renewing();
