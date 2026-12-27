// What the parts of a quadlet are, to colour them. The rules are podman's, as
// in crates/quadlet/src/file.rs.

export type PartKind = "section" | "key" | "comment" | "text";

export interface Part {
  kind: PartKind;
  text: string;
  /** Where it leads. */
  href?: string;
}

function linesOf(text: string): string[] {
  const lines = text.split(/\r?\n/);
  // What follows the last line break is only a line if something is there.
  if (lines.at(-1) === "") lines.pop();
  return lines;
}

/** The same for an env file, where only `#` and the first `=` mean something. */
export function highlightEnv(text: string): Part[][] {
  return linesOf(text).map((line) => {
    if (line.trimStart().startsWith("#")) return [{ kind: "comment", text: line }];
    const at = line.indexOf("=");
    if (at < 1) return [{ kind: "text", text: line }];
    return [
      { kind: "key", text: line.slice(0, at) },
      { kind: "text", text: line.slice(at) },
    ];
  });
}

/** What a line after these would be in: a section, and maybe a value that goes on after a `\`. */
export function placeAfter(lines: string[]): { section: string; continues: boolean } {
  let [section, continues] = ["", false];
  for (const line of lines) {
    const bare = line.trim();
    if (bare === "" || bare.startsWith("#") || bare.startsWith(";")) continue;
    if (!continues && bare.startsWith("[")) section = bare.replace(/^\[|\]$/g, "");
    continues = bare.endsWith("\\");
  }
  return { section, continues };
}

/** Makes links of the names of quadlets, as in `Volume=pg.volume:/data`. */
export function link(lines: Part[][], hrefs: ReadonlyMap<string, string>): Part[][] {
  return lines.map((parts) =>
    parts.flatMap((part) => {
      if (part.kind !== "text") return [part];
      const pieces: Part[] = [];
      for (const text of part.text.split(/([\s:,="']+)/)) {
        const href = hrefs.get(text);
        const last = pieces.at(-1);
        if (href) pieces.push({ kind: "text", text, href });
        else if (last && !last.href) last.text += text;
        else pieces.push({ kind: "text", text });
      }
      return pieces.filter(({ text }, i) => text || i === 0);
    }),
  );
}

/** Each line in parts, which together are exactly that line. */
export function highlight(text: string): Part[][] {
  const lines = linesOf(text);
  let continues = false;
  return lines.map((line) => {
    const bare = line.trim();
    // Neither of these ends a value that goes on after a `\`.
    if (bare === "") return [{ kind: "text", text: line }];
    if (bare.startsWith("#") || bare.startsWith(";")) return [{ kind: "comment", text: line }];
    const isValue = continues;
    continues = bare.endsWith("\\");
    if (isValue) return [{ kind: "text", text: line }];
    if (bare.startsWith("[")) return [{ kind: "section", text: line }];
    const at = line.indexOf("=");
    if (at < 1) return [{ kind: "text", text: line }];
    return [
      { kind: "key", text: line.slice(0, at) },
      { kind: "text", text: line.slice(at) },
    ];
  });
}
