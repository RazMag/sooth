// Which page an address is, and moving between them without loading anew.

export type Page = "overview" | "apps" | "resources" | "updates" | "machines" | "settings";

/** The page for a path, or null if there is none. */
export function pageOf(path: string): Page | null {
  switch (path.split("/")[1]) {
    case "":
      return path === "/" ? "overview" : null;
    case "apps":
      return "apps";
    case "resources":
      return "resources";
    case "updates":
      return "updates";
    case "machines":
      return "machines";
    case "settings":
      return "settings";
    default:
      return null;
  }
}

/** A unit's side panel in Apps. Its folder isn't part of the address, so moving it breaks no link. */
export interface UnitAddress {
  machine: string;
  file: string;
}

/** The unit whose panel a path opens, or null. */
export function unitOf(path: string): UnitAddress | null {
  const [, page, machine, file, more] = path.split("/");
  if (page !== "apps" || !machine || !file || more) return null;
  try {
    return { machine: decodeURIComponent(machine), file: decodeURIComponent(file) };
  } catch {
    return null;
  }
}

/** What the panel shows: `tab` is left out for the first one. */
export interface View {
  tab?: string | null;
  /** The panel takes the whole page. */
  full?: boolean;
}

export function unitHref({ machine, file }: UnitAddress, { tab, full }: View = {}): string {
  const query = new URLSearchParams();
  if (tab) query.set("tab", tab);
  if (full) query.set("full", "1");
  const path = `/apps/${encodeURIComponent(machine)}/${encodeURIComponent(file)}`;
  return query.size > 0 ? `${path}?${query}` : path;
}

/** The machine whose page a path opens, or null. */
export function machineOf(path: string): string | null {
  const [, page, id, more] = path.split("/");
  if (page !== "machines" || !id || more) return null;
  try {
    return decodeURIComponent(id);
  } catch {
    return null;
  }
}

export const machineHref = (id: string) => `/machines/${encodeURIComponent(id)}`;

/** Where a new quadlet is made. Machines aren't in the way: a unit has a file too. */
export const NEW = "/apps/new";

class Router {
  #path = $state(location.pathname);
  #search = $state(location.search);
  readonly page = $derived(pageOf(this.#path));
  readonly query = $derived(new URLSearchParams(this.#search));
  // Compared by its text, so that another tab isn't another unit.
  readonly #unit = $derived(JSON.stringify(unitOf(this.#path)));
  readonly unit = $derived(JSON.parse(this.#unit) as UnitAddress | null);

  readonly machine = $derived(machineOf(this.#path));

  readonly creating = $derived(this.#path === NEW);

  /** Whether one may leave for this address. Says no while there is something to lose. */
  guard: (to: URL) => boolean = () => true;

  constructor() {
    addEventListener("popstate", () => {
      if (this.guard(new URL(location.href))) this.#read();
      // The browser has gone there already.
      else history.pushState(null, "", this.#path + this.#search);
    });
    document.addEventListener("click", (event) => this.#follow(event));
  }

  /** False if the guard said no. `replace` is for steps nobody wants to take back one by one. */
  go(address: string, { replace = false } = {}): boolean {
    if (!this.guard(new URL(address, location.href))) return false;
    if (replace) history.replaceState(null, "", address);
    else history.pushState(null, "", address);
    this.#read();
    scrollTo(0, 0);
    return true;
  }

  #read() {
    this.#path = location.pathname;
    this.#search = location.search;
  }

  /** Plain links work: `<a href="/apps">`. */
  #follow(event: MouseEvent) {
    const other = event.button !== 0 || event.ctrlKey || event.metaKey || event.shiftKey;
    if (other || event.altKey || event.defaultPrevented) return;
    const link = (event.target as Element).closest("a");
    if (!link || link.target || link.hasAttribute("download")) return;
    if (link.origin !== location.origin) return;
    event.preventDefault();
    if (link.href !== location.href) this.go(link.href);
  }
}

export const router = new Router();
