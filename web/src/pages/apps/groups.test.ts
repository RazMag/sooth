import { expect, test } from "vitest";
import type { Kind, Machine, Unit } from "../../api/types.ts";
import { type Filter, list } from "./groups.ts";

const unit = (path: string, more: Partial<Unit> = {}): Unit => {
  const [file, folder = ""] = path.split("/").reverse() as [string, string?];
  const state = { loaded: true, active: "active", sub: "running" } as const;
  const kind = file.split(".").pop() as Kind;
  return { file, folder, kind, service: "", image: null, runs: null, imageFrom: null, autoUpdate: null, pod: null, ports: [], dropIns: [], secrets: [], variables: [], neededVariables: [], syncs: null, volumes: [], onHostNetwork: false, state, ...more };
};

const machine = (id: string, units: Unit[]): Machine => ({
  id,
  ssh: null,
  rev: 1,
  link: { state: "online" },
  facts: null,
  units,
  folder: { folders: [], empty: [], dropIns: [], notText: [], ignored: [] },
  supplies: null,
});

const plain: Filter = { q: "", machine: "", show: "containers", trouble: false, by: "folder" };
/** Each group with its units. */
const shown = (machines: Machine[], filter: Partial<Filter> = {}) =>
  list(machines, { ...plain, ...filter }).groups.map(
    (g) => `${g.machine.id} ${g.name}: ${g.units.map((u) => u.file).join(" ")}`,
  );

test("folders by name, then machine, and those in none last", () => {
  const all = [
    machine("nas", [unit("x.container"), unit("media/b10.container"), unit("media/b9.container")]),
    machine("local", [unit("media/a.container"), unit("data/a.volume")]),
  ];
  expect(shown(all)).toEqual([
    "local media: a.container",
    "nas media: b9.container b10.container",
    "nas No folder: x.container",
  ]);
  expect(shown(all, { by: "machine" })).toEqual([
    "local local: a.container",
    "nas nas: b9.container b10.container x.container",
  ]);
  expect(shown(all, { show: "volumes" })).toEqual(["local data: a.volume"]);
});

test("an empty folder is shown by its folder, unless something is looked for", () => {
  const nas = machine("nas", [unit("media/a.container")]);
  nas.folder.empty = ["archive"];
  expect(shown([nas])).toEqual(["nas archive: ", "nas media: a.container"]);
  expect(shown([nas], { by: "machine" })).toEqual(["nas nas: a.container"]);
  expect(shown([nas], { q: "a" })).toEqual(["nas media: a.container"]);
  expect(shown([nas], { trouble: true })).toEqual([]);
  expect(shown([nas], { machine: "local" })).toEqual([]);
});

test("a name comes before longer ones that begin with it", () => {
  const units = ["app-db.container", "app.container", "app2.container", "app.kube"].map((file) => unit(file));
  expect(shown([machine("nas", units)])).toEqual([
    "nas No folder: app.container app.kube app-db.container app2.container",
  ]);
});

test("pods with their members, also if their file is missing", () => {
  const units = [
    unit("cloud.pod"),
    unit("web.container", { pod: "cloud.pod" }),
    unit("lost.container", { pod: "gone.pod" }),
    unit("alone.container"),
  ];
  const filter = { ...plain, by: "pod" } as const;
  const { groups } = list([machine("nas", units)], filter);
  expect(groups.map((g) => [g.name, g.pod?.file, g.units.length])).toEqual([
    ["cloud", "cloud.pod", 1],
    ["gone", undefined, 1],
    ["No pod", undefined, 1],
  ]);
  expect(shown([machine("nas", units)], { by: "pod", show: "all" })[0]).toBe("nas cloud: cloud.pod web.container");
});

test("filters, and what they leave out", () => {
  const failed = { loaded: true, active: "failed", sub: "failed" } as const;
  const all = [
    machine("nas", [
      unit("media/jellyfin.container", { image: "docker.io/jellyfin/jellyfin:10" }),
      unit("media/sonarr.container", { state: failed }),
      unit("media/films.volume"),
    ]),
    machine("vps", [unit("web.container", { state: failed })]),
  ];
  expect(shown(all, { q: "MEDIA jelly" })).toEqual(["nas media: jellyfin.container"]);
  expect(shown(all, { q: "docker.io" })).toEqual(["nas media: jellyfin.container"]);
  expect(shown(all, { q: "media web" })).toEqual([]);
  expect(shown(all, { machine: "vps" })).toEqual(["vps No folder: web.container"]);
  expect(shown(all, { trouble: true, q: "media" })).toEqual(["nas media: sonarr.container"]);
  const counted = list(all, { ...plain, machine: "nas" });
  expect([counted.total, counted.trouble]).toEqual([3, 1]);
});
