// The single bundled entry point (esbuild -> static/app.js). Pulls in htmx and
// its SSE extension, then the app's own small progressive-enhancement modules.

import htmx from "htmx.org";
import "htmx-ext-sse";

import { initTheme } from "./theme.js";
import { initFilter } from "./filter.js";
import { initBulk } from "./bulk.js";
import { initTabs } from "./tabs.js";
import { initGroups } from "./groups.js";
import { initPodTree } from "./podtree.js";
import { initDragDrop } from "./dragdrop.js";
import { initGitSync } from "./gitsync.js";
import { initNav } from "./nav.js";
import { initMenus } from "./menu.js";
import { initLogs } from "./logs.js";
import { initEditors } from "./editor.js";
import { initEnvVars } from "./envvars.js";
import { initPodGroupField, initPodResourcePickers } from "./podpicker.js";
import { initPodMembersDialog } from "./podmembers.js";
import { initNewResourceRows } from "./podresourcerows.js";
import { initPortLinks } from "./ports.js";
import { initSecrets } from "./secrets.js";
import { initSettingsForm } from "./settings.js";
import { initTooltips } from "./tooltip.js";
import { initConnection } from "./connection.js";

window.htmx = htmx;

// Delegated listeners (theme, filter, nav, menus, tooltips) attach once; the
// DOM-scanning ones (logs, editors) are idempotent and re-run after htmx
// swaps in new content.
function boot() {
  initTheme();
  initFilter();
  initBulk();
  initTabs();
  initGroups();
  initPodTree();
  initDragDrop();
  initGitSync();
  initNav();
  initMenus();
  initLogs();
  initEditors();
  initEnvVars();
  initPodGroupField();
  initPodResourcePickers();
  initNewResourceRows();
  initPodMembersDialog();
  initPortLinks();
  initSettingsForm();
  initSecrets();
  initTooltips();
  initConnection();
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", boot);
} else {
  boot();
}

document.addEventListener("htmx:afterSwap", () => {
  initGroups();
  initPodTree();
  initGitSync();
  initLogs();
  initEditors();
  initEnvVars();
  initPodGroupField();
  initPodResourcePickers();
  initNewResourceRows();
  initPodMembersDialog();
  initPortLinks();
  initSettingsForm();
});
