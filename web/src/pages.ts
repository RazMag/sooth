import type { Page } from "./router.svelte.ts";

/** The pages, in the order of the top bar. */
export const PAGES: { page: Page; href: string; label: string }[] = [
  { page: "overview", href: "/", label: "Overview" },
  { page: "apps", href: "/apps", label: "Apps" },
  { page: "resources", href: "/resources", label: "Resources" },
  { page: "updates", href: "/updates", label: "Updates" },
  { page: "machines", href: "/machines", label: "Machines" },
  { page: "settings", href: "/settings", label: "Settings" },
];
