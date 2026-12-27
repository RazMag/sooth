// What can come next where one is typing in a quadlet. No CodeMirror here.

import type { Kind } from "../api/types.ts";
import { placeAfter } from "../highlight.ts";
import { SECTION } from "../templates.ts";
import data from "./keys.json" with { type: "json" };

/** A key as podman's manual has it. Systemd's own have only their name. */
export interface Key {
  key: string;
  text?: string;
  /** A value for it. */
  example?: string;
  /** All values there are, if there are only a few. */
  values?: string[];
  /** The first version of podman that reads it, if older ones don't. */
  since?: string;
  /** The first that doesn't any more. */
  until?: string;
  /** Since when it takes the name of a quadlet. Systemd only knows services. */
  quadlets?: string;
}

/** What the suggestions depend on. */
export interface About {
  kind: Kind;
  /** The machine's version, if it's known. */
  podman: string | null;
  /** The files of the other quadlets on that machine. */
  quadlets: () => string[];
  /** The names of the machine's secrets. */
  secrets: () => string[];
  /** Those of its variables. */
  variables: () => string[];
}

export interface Suggestion {
  /** What it's found by. */
  label: string;
  /** What is written, if it's more than that. */
  insert?: string;
  key?: Key;
}

export interface Suggestions {
  /** They take the place of this part of the line. */
  from: number;
  to: number;
  all: Suggestion[];
}

const SECTIONS = data.sections as Record<string, Key[]>;

/** Whether podman `version` is `other` or newer. */
function atLeast(version: string, other: string): boolean {
  const [a, b] = [version, other].map((v) => v.split(".").map(Number));
  for (const i of [0, 1]) {
    const by = (a?.[i] ?? 0) - (b?.[i] ?? 0);
    if (by !== 0) return by > 0;
  }
  return true;
}

/** Whether that podman reads it. Without a version nothing is ruled out. */
export function reads(podman: string | null, { since, until }: Key): boolean {
  if (!podman) return true;
  return (!since || atLeast(podman, since)) && (!until || !atLeast(podman, until));
}

export const keyOf = (section: string, name: string): Key | undefined =>
  SECTIONS[section]?.find(({ key }) => key === name);

/** The sections a quadlet of this kind can have. */
const sectionsOf = (kind: Kind) => ["Unit", SECTION[kind], "Service", "Install", "Quadlet"];

/** Which kinds of quadlets a key takes, as in crates/quadlet/src/refs.rs. */
const TAKES: Record<string, { in: string[]; kinds: Kind[]; then?: string }> = {
  Image: { in: ["Container", "Volume"], kinds: ["image", "build"] },
  Pod: { in: ["Container"], kinds: ["pod"] },
  Network: { in: ["Container", "Pod", "Kube", "Build"], kinds: ["network", "container"] },
  Volume: { in: ["Container", "Pod", "Build"], kinds: ["volume"], then: ":" },
};

/** `lines` are those up to the cursor, and `rest` is what follows it on its line. */
export function suggest(lines: string[], rest: string, about: About): Suggestions | undefined {
  const line = lines.at(-1) ?? "";
  const { section, continues } = placeAfter(lines.slice(0, -1));
  if (continues || /^\s*[#;]/.test(line)) return undefined;
  const start = /^\s*/.exec(line)![0].length;
  const name = line.slice(start);

  if (name.startsWith("[") || (section === "" && !name.includes("="))) {
    if (/\]/.test(name)) return undefined;
    const to = line.length + (/^\w*\]?/.exec(rest)?.[0].length ?? 0);
    return { from: start, to, all: sectionsOf(about.kind).map((one) => ({ label: `[${one}]` })) };
  }

  if (!name.includes("=")) {
    if (!/^\w*$/.test(name)) return undefined;
    const all = (SECTIONS[section] ?? []).filter((key) => reads(about.podman, key));
    const to = line.length + (/^\w*=?/.exec(rest)?.[0].length ?? 0);
    return { from: start, to, all: all.map((key) => ({ label: key.key, insert: `${key.key}=`, key })) };
  }

  // Anywhere in a value.
  const variable = /\$\{(\w*)$/.exec(line)?.[1];
  if (variable !== undefined && !/^\w/.test(rest)) {
    const to = line.length + (rest.startsWith("}") ? 1 : 0);
    return { from: line.length - variable.length, to, all: about.variables().map((label) => ({ label, insert: `${label}}` })) };
  }

  const at = line.indexOf("=") + 1;
  const found = values(section, line.slice(start, at - 1).trimEnd(), line.slice(at).trimStart(), about);
  if (!found) return undefined;
  const from = line.length - found.typed.length;
  // Not in the middle of something that is there already.
  return /^[^\s:,]/.test(rest) ? undefined : { from, to: line.length, all: found.all };
}

function values(section: string, name: string, value: string, about: About) {
  const quadlets = (kinds?: Kind[], then = "") =>
    about
      .quadlets()
      .filter((file) => !kinds || kinds.some((kind) => file.endsWith(`.${kind}`)))
      .map((file): Suggestion => ({ label: file, insert: file + then }));

  const takes = TAKES[name];
  if (takes?.in.includes(section)) {
    return /[\s:,]/.test(value) ? undefined : { typed: value, all: quadlets(takes.kinds, takes.then) };
  }
  if (section === "Container" && name === "Secret") {
    return /[\s,]/.test(value) ? undefined : { typed: value, all: about.secrets().map((label) => ({ label })) };
  }
  if (section === "Container" && name === "Mount") {
    const typed = /(?:^|,)(?:source|src)=([^,]*)$/.exec(value)?.[1];
    return typed === undefined ? undefined : { typed, all: quadlets(["volume"]) };
  }
  const key = keyOf(section, name);
  if (key?.quadlets) {
    // Several, with spaces between them.
    const typed = /\S*$/.exec(value)![0];
    const known = !about.podman || atLeast(about.podman, key.quadlets);
    return known ? { typed, all: quadlets() } : undefined;
  }
  return key?.values && !/\s/.test(value)
    ? { typed: value, all: key.values.map((label): Suggestion => ({ label })) }
    : undefined;
}
