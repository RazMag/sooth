import { expect, test } from "vitest";
import data from "./keys.json" with { type: "json" };
import { type About, keyOf, reads, suggest } from "./suggest.ts";

const about: About = {
  kind: "container",
  podman: "5.4.2",
  secrets: () => ["db-password", "key"],
  variables: () => ["HOME", "TAG"],
  quadlets: () => ["pg.volume", "web.network", "blog.pod", "db.container", "app.build"],
};
/** With `|` where the cursor is. */
const at = (text: string, more: Partial<About> = {}) => {
  const [before = "", after = ""] = text.split("|");
  return suggest(before.split("\n"), after.split("\n")[0]!, { ...about, ...more });
};
const labels = (text: string, more?: Partial<About>) => at(text, more)?.all.map(({ label }) => label);

test("the keys of the section one is in", () => {
  expect(labels("[Container]\nPub|")).toContain("PublishPort");
  expect(labels("[Container]\nPub|")).not.toContain("WantedBy");
  expect(labels("[Container]\nImage=a\n[Install]\nW|")).toContain("WantedBy");
  expect(labels("[Service]\nRes|")).toContain("Restart");
  // Podman refuses these.
  expect(labels("[Service]\nUs|")).not.toContain("User");
  expect(labels("[Nonsense]\nPub|")).toEqual([]);
});

test("only what that podman reads", () => {
  expect(labels("[Container]\nMem|")).not.toContain("Memory");
  expect(labels("[Container]\nMem|", { podman: "5.10.0" })).toContain("Memory");
  expect(labels("[Container]\nMem|", { podman: null })).toContain("Memory");
  const key = { key: "Old", since: "5.6", until: "6.0" };
  expect(["5.5.9", "5.6.0", "5.10.1", "6.0.0"].map((version) => reads(version, key))).toEqual([false, true, true, false]);
});

test("a key takes the place of the one that is there", () => {
  expect(at("[Container]\n  Pub|lishPort=80")).toMatchObject({ from: 2, to: 14 });
  const key = at("[Container]\nPub|")?.all.find(({ label }) => label === "PublishPort");
  expect(key?.insert).toBe("PublishPort=");
});

test("sections, at the top and after a bracket", () => {
  const all = ["[Unit]", "[Container]", "[Service]", "[Install]", "[Quadlet]"];
  expect(labels("|")).toEqual(all);
  expect(labels("[Unit]\n[Se|]")).toEqual(all);
  expect(at("[Unit]\n[Se|]")).toMatchObject({ from: 0, to: 4 });
  expect(labels("[P|", { kind: "pod" })).toContain("[Pod]");
});

test("the quadlets a value can name", () => {
  expect(at("[Container]\nVolume=|")?.all).toEqual([{ label: "pg.volume", insert: "pg.volume:" }]);
  expect(labels("[Container]\nVolume=pg.volume:/|")).toBeUndefined();
  expect(labels("[Container]\nNetwork = we|")).toEqual(["web.network", "db.container"]);
  expect(at("[Container]\nNetwork = we|")).toMatchObject({ from: 10, to: 12 });
  expect(labels("[Container]\nPod=|")).toEqual(["blog.pod"]);
  expect(labels("[Container]\nImage=|")).toEqual(["app.build"]);
  expect(labels("[Container]\nMount=type=volume,source=p|")).toEqual(["pg.volume"]);
  // That isn't a reference.
  expect(labels("[Image]\nImage=|", { kind: "image" })).toBeUndefined();
});

test("dependencies take quadlets since podman 5.5", () => {
  expect(labels("[Unit]\nAfter=|")).toBeUndefined();
  expect(labels("[Unit]\nAfter=network.target d|", { podman: "5.5.0" })).toContain("db.container");
  expect(at("[Unit]\nAfter=network.target d|", { podman: "5.5.0" })).toMatchObject({ from: 21, to: 22 });
});

test("secrets and variables of the machine", () => {
  expect(labels("[Container]\nSecret=|")).toEqual(["db-password", "key"]);
  expect(labels("[Container]\nSecret=key,|")).toBeUndefined();
  expect(at("[Container]\nImage=x:${T|}")).toEqual({
    from: 10,
    to: 12,
    all: [{ label: "HOME", insert: "HOME}" }, { label: "TAG", insert: "TAG}" }],
  });
  expect(labels("[Container]\nExec=a $|")).toBeUndefined();
});

test("values, if there are only a few", () => {
  expect(labels("[Container]\nAutoUpdate=|")).toEqual(["registry", "local"]);
  expect(labels("[Container]\nReadOnly=t|")).toEqual(["true", "false"]);
  expect(labels("[Container]\nMemory=|")).toBeUndefined();
});

test("nothing in comments and values that go on", () => {
  expect(at("[Container]\n# Pub|")).toBeUndefined();
  expect(at("[Container]\nExec=a \\\nPub|")).toBeUndefined();
  expect(at("[Container]\nExec=a \\\n# not this\n\n b\nPub|")).toBeDefined();
});

test("every key of podman is explained", () => {
  for (const section of ["Container", "Pod", "Volume", "Network", "Kube", "Image", "Build", "Quadlet"] as const) {
    expect(data.sections[section].length, section).toBeGreaterThan(1);
    for (const { key, text } of data.sections[section]) {
      expect(text, `${section} ${key}`).toMatch(/[.!?]$/);
      expect(text.length, `${section} ${key}`).toBeLessThan(600);
    }
  }
  expect(keyOf("Container", "PublishPort")).toMatchObject({ example: "8080:80" });
});
