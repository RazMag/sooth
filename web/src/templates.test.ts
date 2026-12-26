import { expect, test } from "vitest";
import { fileName, HAS_IMAGE, KINDS, template } from "./templates.ts";

test("the ending can be typed or not", () => {
  expect(fileName(" web ", "container")).toBe("web.container");
  expect(fileName("web.container", "container")).toBe("web.container");
  expect(fileName("web.container", "volume")).toBe("web.container.volume");
});

test("each kind has its section, and nothing podman can't read", () => {
  for (const { kind } of KINDS) {
    const text = template(kind, "web", "docker.io/library/caddy:2");
    expect(text).toContain(`[${kind[0]!.toUpperCase()}${kind.slice(1)}]\n`);
    expect(text.includes("\nImage=docker.io/library/caddy:2\n")).toBe(HAS_IMAGE.includes(kind));
    for (const line of text.split("\n")) expect(line).toMatch(/^(|#.*|\[\w+\]|\w+=.*)$/);
    expect(text).toMatch(/[^\n]\n$/);
    expect(text).not.toContain("\n\n\n");
  }
});
