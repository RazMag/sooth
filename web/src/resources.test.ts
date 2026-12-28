import { expect, test } from "vitest";
import type { Machine, Port, Supplies, Unit } from "./api/types.ts";
import { missing, names, RESOURCES, resources, sentence } from "./resources.ts";

const unit = (name: string, more: Partial<Unit> = {}): Unit => ({
  file: `${name}.container`,
  folder: "",
  kind: "container",
  service: "",
  image: null, runs: null, imageFrom: null, autoUpdate: null,
  pod: null,
  ports: [],
  dropIns: [],
  secrets: [],
  variables: [],
  neededVariables: [], syncs: null, volumes: [],
  onHostNetwork: false,
  state: null,
  ...more,
});
const none: Supplies = { secrets: [], volumes: [], problem: null, logins: [], variables: [] };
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

const port = (by: string, host: string | null, container: string, more: Partial<Port> = {}): Port => ({
  host, container, protocol: "tcp", address: null, by: `${by}.container`, hostNetwork: false, answering: [], clashes: [], ...more,
});

test("each port once, with who answers and who else wants it", () => {
  const shared = port("app", "80", "80", { by: "app.pod", answering: [{ file: "web.container", declared: true }] });
  const units = [
    unit("app", { file: "app.pod", kind: "pod", ports: [shared] }),
    unit("web", { pod: "app.pod", ports: [shared] }),
    unit("a", { ports: [port("a", "8080", "80", { clashes: ["b.container"] })] }),
    unit("b", { ports: [port("b", "8080", "90", { clashes: ["a.container"] }), port("b", null, "70")] }),
  ];
  // Podman isn't needed to know them.
  const all = resources("ports", [machine("nas", units, null)]);
  expect(shown(all)).toEqual(["nas 80/tcp: web", "nas 8080/tcp: a and b (Used twice)", "nas b.container:70/tcp: b"]);
  expect(all.map(({ label }) => label)).toEqual([undefined, undefined, "Random"]);
  expect(sentence(all[1]!)).toBe("a and b want the same port on nas: 8080/tcp.");
});

test("not too many names", () => {
  expect(names(["a", "b", "c", "d"].map((name) => unit(name)))).toBe("a, b, c and 1 more");
});

test("volumes are those of podman and those a quadlet asks for", () => {
  const files = [
    unit("db", { file: "db.volume", kind: "volume", volumes: ["systemd-db"] }),
    unit("db", { volumes: ["systemd-db"] }),
    unit("new", { volumes: ["fresh"] }),
  ];
  const nas = machine("nas", files, { volumes: [{ name: "old", driver: "local" }, { name: "systemd-db", driver: "local" }] });
  const all = resources("volumes", [nas, machine("away", files, null)]);
  expect(all.map(({ name, quadlet, users }) => [name, quadlet?.file, users.length])).toEqual([
    ["fresh", undefined, 1],
    ["old", undefined, 0],
    ["systemd-db", "db.volume", 1],
  ]);
  const [{ cell, alone }] = RESOURCES.volumes.columns as [(typeof RESOURCES.volumes.columns)[0]];
  const at = Date.UTC(2026, 0, 10);
  const said = (more: object) => [cell({ ...all[2]!, ...more }, at), alone!({ ...all[2]!, ...more }, at)];
  // Not asked yet, nothing there, one there, and not known.
  expect(said({})).toEqual(["", ""]);
  expect(said({ copies: { files: [] } })).toEqual(["Never", "No backup"]);
  expect(said({ copies: { files: [{ file: "", volume: "", size: 1, at: at - 5 * 3_600_000 }] } })).toEqual(["5 h ago", "Backed up 5 h ago"]);
  expect(said({ copies: { files: [], problem: new Error() } })).toEqual(["Can't tell", "Can't read its backups"]);
  expect(cell(all[0]!, at)).toBe("Not made yet");
  // Podman makes them.
  expect(missing(nas, files[2]!).volumes).toEqual([]);
});
