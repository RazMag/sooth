import { expect, test, vi } from "vitest";
import type { Kind, Machine, Unit } from "../api/types.ts";
import { find } from "./find.ts";

const unit = (file: string, more: Partial<Unit> = {}): Unit => {
  const state = { loaded: true, active: "active", sub: "running" } as const;
  const kind = file.split(".").pop() as Kind;
  return { file, folder: "", kind, service: "", image: null, runs: null, imageFrom: null, autoUpdate: null, pod: null, ports: [], dropIns: [], secrets: [], variables: [], neededVariables: [], syncs: null, volumes: [], onHostNetwork: false, state, ...more };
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

const stopped = { loaded: true, active: "inactive", sub: "dead" } as const;
const all = [
  machine("nas", [
    unit("caddy.container", { image: "docker.io/library/caddy:2" }),
    unit("caddy-data.volume"),
    unit("restic.container", { state: stopped }),
  ]),
  machine("vps", [unit("my-caddy.container"), unit("web.container", { image: "ghcr.io/x/caddy-ui" })]),
];
const labels = (query: string, live = () => true) => find(query, all, live).targets.map(({ label }) => label);

test("the best match first", () => {
  expect(labels("caddy")).toEqual(["caddy", "caddy-data", "my-caddy", "web"]);
  expect(labels("caddy vps")).toEqual(["my-caddy", "web"]);
  expect(labels("nothing like it")).toEqual([]);
});

test("pages, machines and what is new", () => {
  expect(labels("").slice(0, 10)).toEqual(
    ["Overview", "Apps", "Resources", "Updates", "Machines", "Settings", "New quadlet", "nas", "vps", "caddy"],
  );
  expect(labels("over")).toEqual(["Overview"]);
  expect(labels("new")).toEqual(["New quadlet"]);
  expect(labels("nas")[0]).toBe("nas");
  expect(find("nas", all.slice(0, 1), () => true).targets.map(({ what }) => what)).not.toContain("machine");
});

test("actions only if asked for, and only those that are possible", () => {
  expect(labels("caddy").join()).not.toMatch(/Restart|Stop/);
  expect(labels("restart caddy")).toEqual(["Restart caddy", "Restart my-caddy", "Restart web"]);
  expect(labels("caddy sto nas")).toEqual(["Stop caddy"]);
  expect(labels("start restic")).toEqual(["Start restic"]);
  expect(labels("logs web")).toEqual(["Logs of web"]);
  // A name can begin like one.
  expect(labels("rest")).toEqual(["restic"]);
  expect(labels("restart caddy", () => false)).toEqual([]);
});

test("secrets and the like only if asked for", () => {
  const supplies = {
    secrets: [{ name: "caddy-key", changed: "2026-01-01T00:00:00Z" }],
    problem: null,
    volumes: [], logins: [],
    variables: [{ name: "CADDY_DIR", value: "/srv", file: null, ours: false }],
  };
  const labels = (query: string) => find(query, [{ ...all[0]!, supplies }], () => true).targets.map(({ label }) => label);
  expect(labels("")).not.toContain("caddy-key");
  expect(labels("secret caddy")).toEqual(["caddy-key"]);
  expect(labels("caddy_d")).toEqual(["CADDY_DIR"]);
});

test("no more than fit", () => {
  const many = [machine("nas", Array.from({ length: 80 }, (_, i) => unit(`app-${i}.container`)))];
  const { targets, more } = find("app", many, vi.fn(() => true), 50);
  expect([targets.length, more]).toEqual([50, 31]);
  expect(targets[1]?.label).toBe("app-1");
});
