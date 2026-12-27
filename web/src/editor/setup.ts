// The editor. Loaded only once someone edits: it's larger than all the rest.

import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { EditorState, RangeSetBuilder, StateEffect, StateField, type Text } from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  EditorView,
  keymap,
  lineNumbers,
  repositionTooltips,
} from "@codemirror/view";
import type { Part } from "../highlight.ts";
import { closeList, help } from "./complete.ts";
import type { About } from "./suggest.ts";

// The same looks as in ui/CodeBox.svelte. Tailwind's classes don't reach in here.
const LOOK = EditorView.theme({
  "&": { color: "var(--color-ink)", backgroundColor: "var(--color-surface)", fontSize: "var(--text-label)" },
  "&.cm-focused": { outline: "none" },
  // An iPhone zooms in on anything smaller that one types in.
  "@media (pointer: coarse)": { ".cm-scroller": { fontSize: "var(--text-folder)" } },
  ".cm-scroller": { fontFamily: "var(--font-mono)", lineHeight: "24px" },
  ".cm-content": { padding: "8px 0", caretColor: "var(--color-ink)" },
  ".cm-line": { padding: "0 16px 0 0" },
  ".cm-gutters": { color: "var(--color-muted)", backgroundColor: "transparent", border: "none" },
  ".cm-lineNumbers .cm-gutterElement": { minWidth: "48px", padding: "0 16px 0 0" },
  ".section": { fontWeight: "700", color: "var(--color-accent)" },
  ".key": { fontWeight: "500" },
  ".comment": { color: "var(--color-muted)" },
  ".wrong": { backgroundColor: "var(--color-bad-soft)" },
});

const MARKS = {
  section: Decoration.mark({ class: "section" }),
  key: Decoration.mark({ class: "key" }),
  comment: Decoration.mark({ class: "comment" }),
};

type Highlight = (text: string) => Part[][];

function colours(doc: Text, highlight: Highlight): DecorationSet {
  const marks = new RangeSetBuilder<Decoration>();
  highlight(doc.toString()).forEach((parts, i) => {
    let { from } = doc.line(i + 1);
    for (const { kind, text } of parts) {
      if (kind !== "text" && text) marks.add(from, from + text.length, MARKS[kind]);
      from += text.length;
    }
  });
  return marks.finish();
}

const coloured = (highlight: Highlight) =>
  StateField.define<DecorationSet>({
    create: (state) => colours(state.doc, highlight),
    update: (now, change) => (change.docChanged ? colours(change.state.doc, highlight) : now),
    provide: (field) => EditorView.decorations.from(field),
  });

const setWrong = StateEffect.define<number[]>();
const wrong = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(now, change) {
    for (const effect of change.effects) {
      if (!effect.is(setWrong)) continue;
      const { doc } = change.state;
      const lines = effect.value.filter((n) => n >= 1 && n <= doc.lines).sort((a, b) => a - b);
      const mark = Decoration.line({ class: "wrong" });
      return Decoration.set([...new Set(lines)].map((n) => mark.range(doc.line(n).from)));
    }
    return now.map(change.changes);
  },
  provide: (field) => EditorView.decorations.from(field),
});

export interface Editor {
  focus(): void;
  /** Marks lines with something wrong, counted from 1. */
  mark(lines: number[]): void;
  /** Closes the list of suggestions. False if there is none. */
  closeList(): boolean;
  /** What is above has grown by that much. The line one types in stays in sight. */
  moved(by: number): void;
  close(): void;
}

/** At the bottom it's the navigation on a phone. */
const BELOW = 80;

export interface Options {
  text: string;
  /** What the parts of the text are. */
  highlight: Highlight;
  /** If it's a quadlet or a drop-in, what to go by when suggesting something. */
  about?: About;
  /** For screen readers. */
  label: string;
  changed: (text: string) => void;
  /** How much of the window's top is covered, so that the cursor isn't under it. */
  covered: () => number;
}

export function open(host: HTMLElement, { text, highlight, about, label, changed, covered }: Options): Editor {
  // The editor brings its own styles. The server's content policy forbids adding
  // them to the page, but not to a shadow root, where they aren't an element.
  const root = host.shadowRoot ?? host.attachShadow({ mode: "open" });
  // Line breaks stay what they are. Any that differ from the rest are part of
  // their line.
  const breaks = text.match(/\r?\n/g) ?? [];
  const lineBreak = breaks.length > 0 && breaks.every((b) => b === "\r\n") ? "\r\n" : "\n";
  const state = EditorState.create({
    doc: text,
    extensions: [
      EditorState.lineSeparator.of(lineBreak),
      EditorView.lineWrapping,
      EditorView.contentAttributes.of({ "aria-label": label, autocapitalize: "off" }),
      EditorView.updateListener.of((update) => {
        if (update.docChanged) changed(update.state.sliceDoc());
      }),
      EditorView.scrollMargins.of(() => ({ top: covered(), bottom: BELOW })),
      lineNumbers(),
      history(),
      about ? help(about) : [],
      keymap.of([...defaultKeymap, ...historyKeymap]),
      coloured(highlight),
      wrong,
      LOOK,
    ],
  });
  const view = new EditorView({ state, parent: root, root });
  return {
    focus: () => view.focus(),
    mark: (lines) => view.dispatch({ effects: setWrong.of(lines) }),
    closeList: () => closeList(view),
    moved(by) {
      const { head } = view.state.selection.main;
      const now = view.hasFocus && view.coordsAtPos(head);
      const bottom = innerHeight - BELOW;
      // Someone who has scrolled away from it wants to be there.
      if (now && now.bottom > bottom && now.bottom - by <= bottom) {
        view.dispatch({ effects: EditorView.scrollIntoView(head, { y: "nearest" }) });
      }
      repositionTooltips(view);
    },
    close: () => view.destroy(),
  };
}
