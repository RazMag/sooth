import { expect, test } from "vitest";
import type { Machine, Supplies, Unit } from "./api/types.ts";
import { missing, names, resources, sentence } from "./resources.ts";

const unit = (name: string, more: Partial<Unit> = {}): Unit => ({
  file: `${name}.container`,
  folder: "",
  kind: "container",
  service: "",
  image: null,
  pod: null,
  ports: [],
  dropIns: [],
  secrets: [],
  variables: [],
  neededVariables: [],
  state: null,
  ...more,
});
const none: Supplies = { secrets: [], problem: null, logins: [], variables: [] };
const machine = (id: string, units: Unit[], supplies: Partial<Supplies> | null = {}): Machine => ({
  id,
  ssh: null,
  rev: 1,
  link: { state: "online" },
  facts: null,
  units,
  folder: { folders: [], empty: [], dropIns: [], notText: [], ignored: [] },
  supplies: supplies && { ...none, ...supplies },
});
const shown = (all: ReturnType<typeof resources>) =>
  all.map(({ machine, name, users, problem }) => `${machine.id} ${name}: ${names(users) || "-"}${problem ? ` (${problem})` : ""}`);

test("secrets with those that are needed and missing", () => {
  const units = [unit("db", { secrets: ["pw", "gone"] }), unit("web", { secrets: ["pw"] })];
  const secrets = ["pw", "old"].map((name) => ({ name, changed: "" }));
  const all = resources("secrets", [machine("nas", units, { secrets }), machine("a", [], { secrets })]);
  expect(shown(all)).toEqual(["nas gone: db (Missing)", "a old: -", "nas old: -", "a pw: -", "nas pw: db and web"]);
  expect(sentence(all[0]!)).toBe("db needs the secret gone, which isn't on nas.");
  // Nobody knows.
  expect(shown(resources("secrets", [machine("nas", units, { problem: "no podman" })]))).toEqual([]);
  expect(missing(machine("nas", units, null), units[0]!).secrets).toEqual([]);
});

test("variables that nobody needs aren't missing", () => {
  const units = [unit("a", { variables: ["HOME", "TAG", "MAINPID", "NEW"], neededVariables: ["HOME", "TAG", "NEW"] })];
  const variables = [
    { name: "HOME", value: "/home/me", file: null, ours: false },
    { name: "NEW", value: null, file: "50-sooth.conf", ours: true },
  ];
  expect(shown(resources("variables", [machine("nas", units, { variables })]))).toEqual([
    "nas HOME: a",
    "nas NEW: a (Not read yet)",
    "nas TAG: a (Missing)",
  ]);
});

test("a login is for the images of its registry", () => {
  const images = ["ghcr.io/team/x:1", "ghcr.io/teams/x", "caddy:2", "library/nginx", "docker.io/a/b", "own.image", "localhost/x"];
  const units = images.map((image, i) => unit(`c${i}`, { image }));
  const login = (registry: string, saved: boolean) => ({ registry, user: "me", session: !saved, saved });
  const logins = [login("ghcr.io/team", true), login("docker.io", false)];
  expect(shown(resources("registries", [machine("nas", units, { logins })]))).toEqual([
    "nas docker.io: c2, c3 and c4 (Lost)",
    "nas ghcr.io/team: c0",
  ]);
});

test("not too many names", () => {
  expect(names(["a", "b", "c", "d"].map((name) => unit(name)))).toBe("a, b, c and 1 more");
});
