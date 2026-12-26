import { SvelteSet } from "svelte/reactivity";
import { type UnitAddress, unitHref } from "../../router.svelte.ts";

/** Which rows have their box ticked. Only those the list shows count. */
class Selection {
  // Replaced and never changed: every row would otherwise hear of every other.
  #all = $state.raw<ReadonlySet<string>>(new Set());

  has(unit: UnitAddress): boolean {
    return this.#all.has(unitHref(unit));
  }

  set(units: UnitAddress[], on: boolean) {
    const all = new Set(this.#all);
    for (const unit of units) {
      if (on) all.add(unitHref(unit));
      else all.delete(unitHref(unit));
    }
    this.#all = all;
  }

  clear() {
    this.#all = new Set();
  }
}

/** Which groups are closed. Kept in this browser. */
class Closed {
  readonly #keys = new SvelteSet<string>();

  constructor() {
    try {
      const saved: unknown = JSON.parse(localStorage.getItem("apps.closed") ?? "[]");
      if (Array.isArray(saved)) for (const key of saved) this.#keys.add(String(key));
    } catch {
      // Storage can be forbidden, and can hold anything.
    }
  }

  has(key: string): boolean {
    return this.#keys.has(key);
  }

  toggle(key: string) {
    if (!this.#keys.delete(key)) this.#keys.add(key);
    try {
      localStorage.setItem("apps.closed", JSON.stringify([...this.#keys]));
    } catch {
      // Then it lasts until the page is closed.
    }
  }
}

export const selection = new Selection();
export const closed = new Closed();
