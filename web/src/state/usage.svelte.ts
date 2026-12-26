import type { Attachment } from "svelte/attachments";
import { SvelteMap } from "svelte/reactivity";
import { unitUsage } from "../api/client.ts";
import { type UnitAddress, unitHref } from "../router.svelte.ts";
import { STARTS } from "../templates.ts";
import { type Before, type Reading, reading } from "../usage.ts";
import { machines } from "./machines.svelte.ts";

const OFTEN = 5_000;
/** For what has just come into view: soon, but not once for each while scrolling. */
const SOON = 150;
/** Two readings make one number. */
const AGAIN = 1_000;
/** What the server answers at once. */
const MOST = 200;

/** One machine's turn. Each has its own, so that a slow one delays no other. */
interface Turn {
  timer?: ReturnType<typeof setTimeout>;
  at: number;
  asking: boolean;
}

/** What units take up, for those that can be seen, while the page can be seen.
 *  It isn't part of the event stream: asking costs the machine some work. */
class Usage {
  readonly #values = new SvelteMap<string, Reading>();
  readonly #before = new Map<string, Before>();
  readonly #seen = new Map<Element, UnitAddress>();
  readonly #turns = new Map<string, Turn>();
  #observer: IntersectionObserver | undefined;

  constructor() {
    document.addEventListener("visibilitychange", () => {
      if (!document.hidden) for (const { machine } of this.#seen.values()) this.#plan(machine, SOON);
    });
  }

  get(unit: UnitAddress): Reading | undefined {
    return this.#values.get(unitHref(unit));
  }

  /** For the element that shows it. */
  watch(unit: UnitAddress): Attachment {
    return (element) => {
      const units = this.#units;
      units.set(element, unit);
      this.#observer ??= new IntersectionObserver((entries) => this.#look(entries));
      this.#observer.observe(element);
      return () => {
        this.#observer?.unobserve(element);
        units.delete(element);
        this.#seen.delete(element);
      };
    };
  }
  readonly #units = new WeakMap<Element, UnitAddress>();

  #look(entries: IntersectionObserverEntry[]) {
    for (const { target, isIntersecting } of entries) {
      const unit = this.#units.get(target);
      if (!unit || !isIntersecting) {
        this.#seen.delete(target);
        continue;
      }
      this.#seen.set(target, unit);
      // Numbers from the last time it was seen are fine while others keep coming.
      const known = this.#values.has(unitHref(unit)) && this.#turns.get(unit.machine)?.timer;
      this.#plan(unit.machine, known ? OFTEN : SOON);
    }
  }

  /** Asks in so many milliseconds, or earlier if that was planned already. */
  #plan(machine: string, wait: number) {
    const turn = this.#turns.get(machine) ?? { at: 0, asking: false };
    this.#turns.set(machine, turn);
    const at = Date.now() + wait;
    if (turn.asking || document.hidden || (turn.timer && turn.at <= at)) return;
    clearTimeout(turn.timer);
    turn.at = at;
    turn.timer = setTimeout(() => void this.#ask(machine, turn), wait);
  }

  async #ask(id: string, turn: Turn) {
    turn.timer = undefined;
    const seen = new Set([...this.#seen.values()].filter((u) => u.machine === id).map((u) => u.file));
    if (seen.size === 0 || document.hidden) return;
    const machine = machines.all.find((m) => m.id === id);
    const online = machines.link === "open" && machine?.link.state === "online";
    const up = (machine?.units ?? []).filter(
      (unit) => seen.has(unit.file) && STARTS.includes(unit.kind) && unit.state?.sub === "running",
    );
    let next = OFTEN;
    if (online && up.length > 0) {
      turn.asking = true;
      const files = up.slice(0, MOST).map((unit) => unit.file);
      try {
        const { at, units } = await unitUsage(id, files);
        const found = new Map(units.map((unit) => [unit.file, unit]));
        for (const file of files) {
          const key = unitHref({ machine: id, file });
          const usage = found.get(file);
          if (!usage) {
            this.#forget(key);
            continue;
          }
          const now = reading(usage, at, this.#before.get(key));
          if (usage.cpu === null) this.#before.delete(key);
          else {
            this.#before.set(key, { at, cpu: usage.cpu });
            if (now.cpu === null) next = AGAIN;
          }
          this.#values.set(key, now);
        }
      } catch {
        // Better nothing than numbers that may be old. If it's the connection,
        // the page says so elsewhere.
        for (const file of files) this.#forget(unitHref({ machine: id, file }));
      }
      turn.asking = false;
    }
    this.#plan(id, next);
  }

  #forget(key: string) {
    this.#values.delete(key);
    this.#before.delete(key);
  }
}

export const usage = new Usage();
