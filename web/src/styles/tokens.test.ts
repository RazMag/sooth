import { readdirSync, readFileSync } from "node:fs";
import { expect, test } from "vitest";

const src = new URL("../", import.meta.url);
const read = (file: string) => readFileSync(new URL(file, src), "utf8");

const tokens = new Map(
  [...read("styles/tokens.css").matchAll(/--color-([\w-]+): light-dark\((#\w{6}), (#\w{6})\)/g)].map(
    ([, name, light, dark]) => [name, { light, dark }],
  ),
);

function luminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((at) => {
    const part = parseInt(hex.slice(at, at + 2), 16) / 255;
    return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string): number {
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

// docs/v2-frontend.md, section 2.2. Text needs 4.5; dots and the edges of
// fields need 3.
test.each([
  ["ink", "ground", 4.5],
  ["ink", "surface", 4.5],
  ["ink", "raised", 4.5],
  ["ink", "bad-soft", 4.5],
  ["ink", "warn-soft", 4.5],
  ["muted", "ground", 4.5],
  ["muted", "surface", 4.5],
  ["muted", "raised", 4.5],
  ["muted", "accent-soft", 4.5],
  ["muted", "bad-soft", 4.5],
  ["muted", "warn-soft", 4.5],
  ["accent", "surface", 4.5],
  ["on-accent", "accent-fill", 4.5],
  ["bad", "surface", 4.5],
  ["bad", "bad-soft", 4.5],
  ["bad", "accent-soft", 4.5],
  ["warn", "warn-soft", 4.5],
  ["added-ink", "added", 4.5],
  ["ok", "surface", 3],
  ["line-field", "surface", 3],
])("%s on %s", (front, back, least) => {
  const [a, b] = [tokens.get(front)!, tokens.get(back)!];
  expect(contrast(a.light!, b.light!)).toBeGreaterThanOrEqual(least);
  expect(contrast(a.dark!, b.dark!)).toBeGreaterThanOrEqual(least);
});

test("colours are only in tokens.css", () => {
  const files = readdirSync(src, { recursive: true, encoding: "utf8" });
  const checked = files.filter((f) => /\.(svelte|css|ts)$/.test(f) && !f.startsWith("styles/tokens"));
  expect(checked.length).toBeGreaterThan(10);
  const colour = /#[0-9a-f]{3,8}\b|\b(rgb|hsl|oklch)a?\(/i;
  expect(checked.filter((f) => colour.test(read(f)))).toEqual([]);
});
