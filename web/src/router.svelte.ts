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

class Router {
  #path = $state(location.pathname);
  readonly page = $derived(pageOf(this.#path));

  constructor() {
    addEventListener("popstate", () => (this.#path = location.pathname));
    document.addEventListener("click", (event) => this.#follow(event));
  }

  go(address: string) {
    history.pushState(null, "", address);
    this.#path = location.pathname;
    scrollTo(0, 0);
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
