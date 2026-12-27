// Suggestions while typing a quadlet, and what a key is for.

import {
  acceptCompletion,
  autocompletion,
  closeCompletion,
  type Completion,
  type CompletionContext,
  type CompletionResult,
  completionStatus,
  startCompletion,
} from "@codemirror/autocomplete";
import type { Extension } from "@codemirror/state";
import { EditorView, hoverTooltip, keymap, tooltips } from "@codemirror/view";
import { placeAfter } from "../highlight.ts";
import { type About, type Key, keyOf, reads, suggest, type Suggestion } from "./suggest.ts";

const PODMAN = "https://docs.podman.io/en/latest/markdown/podman-systemd.unit.5.html";
const SYSTEMD = "https://www.freedesktop.org/software/systemd/man/latest";

function element(tag: string, text = "", look = ""): HTMLElement {
  const made = document.createElement(tag);
  made.textContent = text;
  if (look) made.className = look;
  return made;
}

/** What is known about a key. */
function describe(key: Key, section: string, podman: string | null): HTMLElement {
  const box = element("div", "", "about");
  if (!reads(podman, key)) {
    const which = key.since ? `Podman reads this since version ${key.since}` : `Podman doesn't read this since version ${key.until}`;
    box.append(element("p", `${which}. This machine has ${podman}.`, "warning"));
  }
  if (key.text) {
    const text = element("p");
    // Every other piece is between backticks.
    text.append(...key.text.split("`").map((piece, i) => (i % 2 ? element("code", piece) : piece)));
    box.append(text);
  }
  if (key.example) box.append(element("code", `${key.key}=${key.example}`, "example"));
  const manual = element("a", key.text ? "Podman's manual" : "Systemd's manual") as HTMLAnchorElement;
  manual.href = key.text
    ? PODMAN
    : section === "Service"
      ? `${SYSTEMD}/systemd.directives.html`
      : `${SYSTEMD}/systemd.unit.html#${key.key}=`;
  manual.target = "_blank";
  manual.rel = "noreferrer";
  box.append(manual);
  return box;
}

/** Where there is room: not under a phone's keyboard, and not at the very edge. */
function visible() {
  const { offsetLeft, offsetTop, width, height } = visualViewport ?? { offsetLeft: 0, offsetTop: 0, width: innerWidth, height: innerHeight };
  return { left: offsetLeft + 8, top: offsetTop + 8, right: offsetLeft + width - 8, bottom: offsetTop + height - 8 };
}

export function help(about: About): Extension {
  const option = (one: Suggestion, section: string): Completion => {
    const { key } = one;
    return {
      label: one.label,
      ...(key?.example ? { detail: key.example } : {}),
      ...(key ? { info: () => describe(key, section, about.podman) } : {}),
      apply(view, _, from, to) {
        const insert = one.insert ?? one.label;
        view.dispatch({
          changes: { from, to, insert },
          selection: { anchor: from + insert.length },
          userEvent: "input.complete",
        });
        // What it can be set to may be known too.
        if (key) startCompletion(view);
      },
    };
  };

  const source = ({ state, pos, explicit }: CompletionContext): CompletionResult | null => {
    const line = state.doc.lineAt(pos);
    const lines = state.doc.sliceString(0, pos, "\n").split("\n");
    const found = suggest(lines, line.text.slice(pos - line.from), about);
    if (!found) return null;
    const [from, to] = [line.from + found.from, line.from + found.to];
    // A new line isn't a question, but a `=` is one.
    if (from === pos && !explicit && !line.text.slice(0, pos - line.from).includes("=")) return null;
    const { section } = placeAfter(lines);
    return { from, to, options: found.all.map((one) => option(one, section)) };
  };

  const hover = hoverTooltip((view, pos) => {
    const line = view.state.doc.lineAt(pos);
    const [, space = "", name = ""] = /^(\s*)(\w+)\s*=/.exec(line.text) ?? [];
    const from = line.from + space.length;
    if (!name || pos < from || pos > from + name.length) return null;
    const before = view.state.doc.sliceString(0, Math.max(line.from - 1, 0), "\n").split("\n");
    const { section, continues } = placeAfter(before);
    const key = continues ? undefined : keyOf(section, name);
    if (!key) return null;
    return { pos: from, end: from + name.length, create: () => ({ dom: describe(key, section, about.podman) }) };
  });

  return [
    autocompletion({ override: [source], icons: false, maxRenderedOptions: 300 }),
    tooltips({ tooltipSpace: visible }),
    // Only while the list is open. Otherwise it goes on to the next control.
    keymap.of([{ key: "Tab", run: acceptCompletion }]),
    hover,
    LOOK,
  ];
}

/** True if there was a list. */
export function closeList(view: EditorView): boolean {
  return completionStatus(view.state) === "active" && closeCompletion(view);
}

const BOX = {
  border: "1px solid var(--color-line-strong)",
  borderRadius: "var(--radius-box)",
  backgroundColor: "var(--color-surface)",
  color: "var(--color-ink)",
  boxShadow: "var(--shadow-menu)",
};

const LOOK = EditorView.theme({
  ".cm-tooltip": BOX,
  ".cm-tooltip.cm-tooltip-autocomplete > ul": {
    fontFamily: "var(--font-mono)",
    fontSize: "var(--text-label)",
    maxHeight: "240px",
    maxWidth: "min(420px, calc(100vw - 32px))",
    padding: "4px 0",
  },
  ".cm-tooltip.cm-tooltip-autocomplete > ul > li": {
    display: "flex",
    alignItems: "center",
    gap: "16px",
    minHeight: "32px",
    padding: "0 12px",
  },
  ".cm-tooltip-autocomplete ul li[aria-selected]": {
    backgroundColor: "var(--color-accent-soft)",
    color: "var(--color-ink)",
  },
  ".cm-completionMatchedText": { textDecoration: "none", fontWeight: "700", color: "var(--color-accent)" },
  ".cm-completionDetail": {
    marginLeft: "auto",
    overflow: "hidden",
    textOverflow: "ellipsis",
    fontStyle: "normal",
    color: "var(--color-muted)",
  },
  ".cm-tooltip.cm-completionInfo": { ...BOX, padding: "0", maxWidth: "min(400px, calc(100vw - 32px))" },
  ".about": {
    display: "flex",
    flexDirection: "column",
    alignItems: "flex-start",
    gap: "8px",
    padding: "12px 14px",
    maxWidth: "min(400px, calc(100vw - 32px))",
    boxSizing: "border-box",
    fontFamily: "var(--font-sans)",
    fontSize: "var(--text-label)",
    lineHeight: "1.45",
    whiteSpace: "normal",
    overflowWrap: "anywhere",
  },
  ".about p": { margin: "0" },
  ".about code": { fontFamily: "var(--font-mono)" },
  ".about .example": {
    padding: "4px 8px",
    borderRadius: "var(--radius-inner)",
    backgroundColor: "var(--color-raised)",
  },
  ".about .warning": { color: "var(--color-warn)", fontWeight: "500" },
  ".about a": { color: "var(--color-accent)", fontWeight: "500" },
  // Fingers need more room.
  "@media (pointer: coarse)": {
    ".cm-tooltip.cm-tooltip-autocomplete > ul > li": { minHeight: "44px" },
  },
});
