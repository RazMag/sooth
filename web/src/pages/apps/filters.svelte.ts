import { router, NEW, type UnitAddress, unitHref, type View } from "../../router.svelte.ts";
import { machines } from "../../state/machines.svelte.ts";
import { type By, type Filter, type Show, SHOW } from "./groups.ts";

/** Those parts of the address that are about the list. */
const NAMES = ["q", "machine", "show", "trouble", "by"] as const;
type Name = (typeof NAMES)[number];

const BY: By[] = ["folder", "pod", "machine"];
const known = <T extends string>(all: T[], value: string | null) => all.find((one) => one === value);

/** What the list shows is in the address, also while the panel is open. So links
 *  within Apps have to come from here, or it's lost. */
class Filters implements Filter {
  /** What was chosen last in this browser, for addresses that don't say. */
  #by = $state<By>("folder");
  readonly q = $derived(router.query.get("q") ?? "");
  readonly machine = $derived(router.query.get("machine") ?? "");
  readonly show = $derived(known(Object.keys(SHOW) as Show[], router.query.get("show")) ?? "containers");
  readonly trouble = $derived(router.query.get("trouble") === "1");
  readonly by = $derived(known(BY, router.query.get("by")) ?? this.#by);

  constructor() {
    try {
      this.#by = known(BY, localStorage.getItem("apps.by")) ?? "folder";
    } catch {
      // Storage can be forbidden.
    }
  }

  /** Something may be hidden. */
  readonly active = $derived(this.q.trim() !== "" || this.machine !== "" || this.trouble);

  /** An empty value takes it away. */
  set(change: Partial<Record<Name, string>>) {
    const query = new URLSearchParams(router.query);
    for (const [name, value] of Object.entries(change)) {
      if (value) query.set(name, value);
      else query.delete(name);
    }
    if (change.by) this.#remember(change.by as By);
    // No step back for every letter.
    router.go(withQuery(location.pathname, query), { replace: true });
  }

  clear() {
    this.set({ q: "", machine: "", trouble: "" });
  }

  /** The list alone. */
  get list() {
    return this.#keep("/apps");
  }

  get create() {
    return this.#keep(NEW);
  }

  unit(unit: UnitAddress, view?: View) {
    return this.#keep(unitHref(unit, view));
  }

  /** The other quadlets on the same machine, by their files. */
  quadlets({ machine, file }: UnitAddress): Map<string, string> {
    const units = machines.all.find(({ id }) => id === machine)?.units ?? [];
    return new Map(units.filter((unit) => unit.file !== file).map((unit) => [unit.file, this.unit({ machine, file: unit.file })]));
  }

  #keep(href: string) {
    const [path, search] = href.split("?") as [string, string?];
    const query = new URLSearchParams(search);
    for (const name of NAMES) {
      const value = router.query.get(name);
      if (value) query.set(name, value);
    }
    return withQuery(path, query);
  }

  #remember(by: By) {
    this.#by = by;
    try {
      localStorage.setItem("apps.by", by);
    } catch {
      // Then it lasts until the page is closed.
    }
  }
}

const withQuery = (path: string, query: URLSearchParams) => (query.size > 0 ? `${path}?${query}` : path);

export const filters = new Filters();
