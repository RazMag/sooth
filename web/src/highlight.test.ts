import { expect, test } from "vitest";
import { highlight, highlightEnv, link } from "./highlight.ts";

const kinds = (text: string) => highlight(text).map((line) => line.map((part) => part.kind).join());

test("the parts of a quadlet", () => {
  const text = "# hi\n[Container]\nImage=a=b\n\n ; also\nnonsense\n";
  expect(kinds(text)).toEqual(["comment", "section", "key,text", "text", "comment", "text"]);
  expect(highlight("Image=a=b")[0]).toEqual([
    { kind: "key", text: "Image" },
    { kind: "text", text: "=a=b" },
  ]);
});

test("a value goes on past blank lines and comments", () => {
  const text = "Exec=a \\\n# why\n\n[b]=c \\\nd=e\nImage=x";
  expect(kinds(text)).toEqual(["key,text", "comment", "text", "text", "text", "key,text"]);
});

test("nothing is lost", () => {
  const text = "\n  Image = x  \n[A]\n#\n=\n\\";
  const back = highlight(text).map((line) => line.map((part) => part.text).join(""));
  expect(back.join("\n")).toBe(text);
  expect(highlight("")).toEqual([]);
});

test("the parts of an env file", () => {
  const kinds = highlightEnv("# hi\n[A]=1\n; B=2 \\\nC\n=x\n").map((line) => line.map((part) => part.kind).join());
  expect(kinds).toEqual(["comment", "key,text", "key,text", "text", "text"]);
});

test("names of quadlets become links, and nothing is lost", () => {
  const text = "[Container]\n# pg.volume\nVolume=pg.volume:/data,z\nAfter=a.container pg.volume.old\n";
  const lines = link(highlight(text), new Map([["pg.volume", "/pg"], ["a.container", "/a"]]));
  expect(lines.map((parts) => parts.map((part) => part.text).join(""))).toEqual(text.split("\n").slice(0, -1));
  expect(lines.map((parts) => parts.filter(({ href }) => href).map((part) => `${part.text} ${part.href}`))).toEqual([
    [],
    [],
    ["pg.volume /pg"],
    ["a.container /a"],
  ]);
});
