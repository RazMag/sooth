import { expect, test, vi } from "vitest";

vi.stubGlobal("location", { pathname: "/", search: "" });
vi.stubGlobal("addEventListener", () => {});
vi.stubGlobal("document", new EventTarget());
const { machineHref, machineOf, resourceHref, resourceOf, unitHref, unitOf } = await import("./router.svelte.ts");

test("a unit's address leads back to it", () => {
  const unit = { machine: "nas", file: "50% a?b@.container" };
  const href = unitHref(unit, { tab: "logs", full: true });
  expect(href).toBe("/apps/nas/50%25%20a%3Fb%40.container?tab=logs&full=1");
  expect(unitOf(href.split("?")[0]!)).toEqual(unit);
  expect(unitHref(unit)).not.toContain("?");
});

test("other addresses open no unit", () => {
  for (const path of ["/", "/apps", "/apps/", "/apps/nas", "/apps/nas/", "/apps/nas/a/b"]) {
    expect(unitOf(path), path).toBeNull();
  }
  expect(unitOf("/machines/nas/syncs")).toBeNull();
  expect(machineOf(machineHref("nas"))).toBe("nas");
  expect(machineHref("nas", "defaults")).toBe("/machines/nas?tab=defaults");
  for (const path of ["/machines", "/machines/", "/apps/nas", "/machines/%"]) expect(machineOf(path), path).toBeNull();
  expect(unitOf("/apps/nas/%")).toBeNull();
});

test("how far into resources", () => {
  const login = { kind: "registries", machine: "nas", name: "ghcr.io/a team" } as const;
  expect(resourceHref(login)).toBe("/resources/registries/nas/ghcr.io%2Fa%20team");
  for (const one of [{}, { kind: "secrets" } as const, login]) expect(resourceOf(resourceHref(one))).toEqual(one);
  for (const path of ["/apps", "/resources/other", "/resources/secrets/nas", "/resources/secrets/nas/a/b", "/resources/secrets/nas/%"]) {
    expect(resourceOf(path), path).toBeNull();
  }
});
