import { expect, test } from "vitest";
import type { Unit } from "./api/types.ts";
import { progress, whyNotRenew } from "./renew.ts";

const unit = (runs: string | null, more: Partial<Unit> = {}) =>
  ({ kind: "container", runs, imageFrom: "web.container", syncs: null, ...more }) as Unit;

test("which containers have something to download", () => {
  expect(whyNotRenew(unit("docker.io/library/caddy:2"))).toBeUndefined();
  expect(whyNotRenew(unit("caddy"))).toBeUndefined();
  for (const other of [
    unit(null),
    unit("localhost/mine:1"),
    unit("quay.io/x@sha256:0123"),
    unit("quay.io/x:${TAG}"),
    unit("quay.io/x:1", { imageFrom: null }),
    unit("quay.io/x:1", { syncs: "media" }),
    unit("quay.io/x:1", { kind: "image" }),
  ]) {
    expect(whyNotRenew(other)).toBeDefined();
  }
});

test("how far they are", () => {
  expect(progress(["updated", "downloading", undefined, "failed"], false)).toBe("Updating… 2 of 4 done");
  expect(progress(["updated", "nothingNew", "nothingNew", "failed"], true)).toBe("1 updated, 2 had the newest image, 1 failed");
  expect(progress(["ready"], true)).toBe("1 updated at the next start");
});
