// Writes src/editor/keys.json: which keys podman reads in which section, since
// which version, and what its manual says about them. Run it with `just keys`
// after a new podman release. Needs `unzip` and systemd.
//
// Podman's sources come from Go's module proxy, which keeps every release.
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

/** The oldest podman sooth is made for. */
const FIRST = [5, 4];
const PROXY = "https://proxy.golang.org/github.com/containers/podman";
/** Those sooth has a kind of quadlet for, and the one they share. */
const SECTIONS = ["Container", "Pod", "Volume", "Network", "Kube", "Image", "Build", "Quadlet"];
/** Enough to know what a key is for. The manual has the rest. */
const LONGEST = 400;

async function get(url) {
  const answer = await fetch(url);
  if (answer.status === 404) return undefined;
  if (!answer.ok) throw new Error(`${url}: ${answer.status}`);
  return Buffer.from(await answer.arrayBuffer());
}

/** The last release of each minor version, oldest first. */
async function releases() {
  const found = new Map();
  for (let major = FIRST[0]; ; major++) {
    const list = await get(`${PROXY}/v${major}/@v/list`);
    if (!list) break;
    for (const [, minor, patch] of list.toString().matchAll(/^v\d+\.(\d+)\.(\d+)$/gm)) {
      if (major === FIRST[0] && Number(minor) < FIRST[1]) continue;
      const name = `${major}.${minor}`;
      const before = found.get(name);
      if (!before || before.patch < Number(patch)) found.set(name, { name, major, minor: Number(minor), patch: Number(patch) });
    }
  }
  return [...found.values()].sort((a, b) => a.major - b.major || a.minor - b.minor);
}

async function sources({ name, major, patch }, folder) {
  const version = `v${name}.${patch}`;
  const file = join(folder, `${version}.zip`);
  writeFileSync(file, await get(`${PROXY}/v${major}/@v/${version}.zip`));
  const read = (path) => execFileSync("unzip", ["-p", file, `*/${path}`], { maxBuffer: 1e8 }).toString();
  return {
    code: read("pkg/systemd/quadlet/quadlet.go"),
    manual: read("docs/source/markdown/podman-systemd.unit.5.md"),
  };
}

/** Which keys podman accepts in each section. */
function accepted(code) {
  const names = new Map([...code.matchAll(/^\s*(Key\w+)\s*=\s*"(\w+)"/gm)].map(([, id, name]) => [id, name]));
  const sections = new Map(SECTIONS.map((section) => [section, new Set()]));
  let at;
  for (const line of code.split("\n")) {
    const start = /^\s*supported(\w+)Keys\s*=/.exec(line) ?? /^\s*(\w+)Group:\s*\{/.exec(line);
    if (start) at = sections.get(start[1]);
    const id = /^\s*(Key\w+):\s*true,/.exec(line)?.[1];
    if (id) at?.add(names.get(id));
  }
  const list = (name) =>
    [...(new RegExp(`\\b${name} *= *\\[[.]*\\]string\\{([^}]*)\\}`).exec(code)?.[1] ?? "").matchAll(/"(\w+)"/g)].map((m) => m[1]);
  return { sections, dependencies: list("unitDependencyKeys"), refused: list("UnsupportedServiceKeys") };
}

/** Without what only means something in a manual. */
const plain = (text) =>
  text
    .replace(/\s+/g, " ")
    .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
    .replace(/\*\*(\w+=[^*]*)\*\*/g, "`$1`")
    .replace(/(\*\*?)(\w[^*]*)\1/g, "$2")
    .replace(/(^|\s)_([^_]+)_(?=\W|$)/g, "$1$2")
    .replace(/\\([^\w\s])/g, "$1")
    .trim();

/** Whole sentences, as many as fit. */
function shorten(text) {
  let short = "";
  for (const sentence of text.split(/(?<=[.!?])(?<!\b(?:i\.e|e\.g)\.)\s+(?=[A-Z`])/)) {
    // It's about a list that isn't shown.
    if (/^(Special cases?\W|For example:)$|values are( supported)?:$/.test(sentence)) continue;
    if (short && short.length + sentence.length > LONGEST) break;
    short += `${short && " "}${sentence}`;
  }
  return short.replace(/:$/, "").replace(/(?<![.!?])$/, ".");
}

/** What the manual says about each key of each section. */
function explained(manual) {
  const sections = new Map();
  for (const part of manual.split(/^## /m)) {
    const section = /^.*\[(\w+)\]/.exec(part)?.[1];
    if (!SECTIONS.includes(section)) continue;
    const examples = new Map(
      [...part.matchAll(/^\| (\w+)=(.*?)\s*\|/gm)].map(([, key, value]) => [key, plain(value)]),
    );
    const keys = new Map();
    for (const about of part.split(/^### /m).slice(1)) {
      const [head, ...lines] = about.split("\n");
      const key = /^`(\w+)=/.exec(head)?.[1];
      if (!key) continue;
      const body = lines.join("\n");
      const texts = [];
      // What follows a list is about that list, which isn't shown.
      const [before] = body.replace(/^```[^]*?^```/gm, "").split(/^(?=[*-] )/m);
      for (const block of before.split(/\n\s*\n/)) {
        if (/^\s*[#|]/.test(block)) break;
        if (block.trim()) texts.push(plain(block));
      }
      const example = examples.get(key);
      // Other lists are of something else.
      const listed = /values are( supported)?:$/.test(texts.at(-1) ?? "") ? body.matchAll(/^[*-] `([\w-]+)`/gm) : [];
      const named = /\b[Cc]urrently (`.*`) are supported/.exec(texts.join(" "))?.[1].matchAll(/`([\w-]+)`/g) ?? [];
      const values = [...listed, ...named].map((m) => m[1]);
      if (values.length === 0 && /^(true|false)$/.test(example ?? "")) values.push("true", "false");
      keys.set(key, {
        text: shorten(texts.filter((one) => !/^For example\b.*:$/i.test(one)).join(" ")),
        ...(example ? { example } : {}),
        ...(values.length > 0 ? { values } : {}),
      });
    }
    sections.set(section, keys);
  }
  return sections;
}

/** The keys that are systemd's own, by name. Its manual isn't ours to copy from. */
function systemd() {
  const all = execFileSync("/usr/lib/systemd/systemd", ["--dump-configuration-items"]).toString();
  const sections = new Map();
  let at;
  for (const line of all.split("\n")) {
    const section = /^\[(\w+)\]/.exec(line)?.[1];
    if (section) sections.set(section, (at = new Map()));
    const [, key, type] = /^(\w+)=(.*)/.exec(line) ?? [];
    if (key) at.set(key, type);
  }
  return sections;
}

const folder = mkdtempSync(join(tmpdir(), "sooth-keys-"));
const all = await releases();
const read = await Promise.all(
  all.map(async (release) => {
    const { code, manual } = await sources(release, folder);
    return { name: release.name, ...accepted(code), manual: explained(manual) };
  }),
).finally(() => rmSync(folder, { recursive: true }));

/** The versions something is in, as far as they aren't all of them. */
function versions(has) {
  const which = read.filter(has);
  const next = read[read.indexOf(which.at(-1)) + 1];
  return {
    ...(which[0] === read[0] ? {} : { since: which[0].name }),
    ...(next ? { until: next.name } : {}),
  };
}

const sections = {};
for (const section of SECTIONS) {
  const names = new Set(read.flatMap((one) => [...one.sections.get(section)]));
  sections[section] = [...names].sort().flatMap((key) => {
    const has = (one) => one.sections.get(section).has(key);
    // The newest text there is, also of a key that is gone. Those without one
    // are only there for old files.
    const about = read.findLast((one) => has(one) && one.manual.get(section)?.has(key));
    return about ? { key, ...about.manual.get(section).get(key), ...versions(has) } : [];
  });
}
const own = systemd();
const refused = new Set(read.flatMap((one) => one.refused));
for (const section of ["Unit", "Service", "Install"]) {
  sections[section] = [...own.get(section)]
    .filter(([key]) => section !== "Service" || !refused.has(key))
    .sort(([a], [b]) => (a < b ? -1 : 1))
    .map(([key, type]) => {
      const takesQuadlets = (one) => one.dependencies.includes(key);
      return {
        key,
        ...(type === "BOOLEAN" ? { values: ["true", "false"] } : {}),
        // Since when podman puts the service in the place of a quadlet's name.
        ...(section === "Unit" && read.some(takesQuadlets)
          ? { quadlets: versions(takesQuadlets).since ?? read[0].name }
          : {}),
      };
    });
}

const empty = Object.entries(sections).filter(([, keys]) => keys.length === 0);
if (empty.length > 0) throw new Error(`found no keys for ${empty.map(([name]) => name).join(", ")}`);
const about =
  "Made by scripts/keys.mjs. The texts and examples are from podman's manual podman-systemd.unit(5), Copyright the Podman authors, Apache License 2.0, shortened.";
writeFileSync(
  new URL("../src/editor/keys.json", import.meta.url),
  `${JSON.stringify({ about, podman: read.map(({ name }) => name), sections }, null, 1)}\n`,
);
const count = SECTIONS.reduce((sum, section) => sum + sections[section].length, 0);
console.log(`${count} keys of podman ${read[0].name} to ${read.at(-1).name}`);
