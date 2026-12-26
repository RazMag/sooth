// Which lines differ between two texts. No Svelte here.

export interface DiffLine {
  kind: "same" | "added" | "removed";
  /** Without its line break. */
  text: string;
  /** Its number in the old text, and in the new one, where it's there. */
  before?: number;
  after?: number;
  /** The last line, and no line break follows. */
  open?: boolean;
}

/** Above this many comparisons what differs is shown as one block. */
const LIMIT = 4_000_000;

// With their line breaks, so that a missing last one counts as a difference.
const split = (text: string) => text.match(/[^\n]*\n|[^\n]+$/g) ?? [];

/** All lines of both, in order. A changed line is a removed and an added one. */
export function diff(before: string, after: string): DiffLine[] {
  const [a, b] = [split(before), split(after)];
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let end = 0;
  while (end < a.length - start && end < b.length - start && a.at(-1 - end) === b.at(-1 - end)) end++;

  const [n, m] = [a.length - start - end, b.length - start - end];
  const small = n * m <= LIMIT;
  // How many lines the rests from here on have in common.
  const common = small ? Array.from({ length: n + 1 }, () => new Uint32Array(m + 1)) : [];
  if (small) {
    for (let i = n - 1; i >= 0; i--) {
      for (let j = m - 1; j >= 0; j--) {
        common[i]![j] =
          a[start + i] === b[start + j]
            ? common[i + 1]![j + 1]! + 1
            : Math.max(common[i + 1]![j]!, common[i]![j + 1]!);
      }
    }
  }

  const lines: DiffLine[] = [];
  let [i, j] = [0, 0];
  const add = (kind: DiffLine["kind"]) => {
    const line = (kind === "added" ? b[j] : a[i])!;
    const entry: DiffLine = { kind, text: line.replace(/\r?\n$/, "") };
    if (!line.endsWith("\n")) entry.open = true;
    if (kind !== "added") entry.before = ++i;
    if (kind !== "removed") entry.after = ++j;
    lines.push(entry);
  };
  while (i < a.length || j < b.length) {
    const [x, y] = [i - start, j - start];
    if (x < 0 || x >= n) {
      if (x >= n && y < m) add("added");
      else add("same");
    } else if (y >= m) add("removed");
    else if (small && a[i] === b[j]) add("same");
    else if (!small || common[x + 1]![y]! >= common[x]![y + 1]!) add("removed");
    else add("added");
  }
  return lines;
}

/** The changes with a few lines around each. A number is how many are left out. */
export function shorten(lines: DiffLine[], around = 3): (DiffLine | number)[] {
  const near = new Set<number>();
  lines.forEach(({ kind }, at) => {
    if (kind === "same") return;
    for (let i = at - around; i <= at + around; i++) near.add(i);
  });
  const out: (DiffLine | number)[] = [];
  lines.forEach((line, at) => {
    // Nothing is gained by leaving out a single line.
    if (near.has(at) || (near.has(at - 1) && near.has(at + 1))) out.push(line);
    else if (typeof out.at(-1) === "number") out[out.length - 1] = (out.at(-1) as number) + 1;
    else out.push(1);
  });
  return out;
}

export function summary(lines: DiffLine[]): string {
  const count = (kind: DiffLine["kind"]) => lines.filter((line) => line.kind === kind).length;
  const [added, removed] = [count("added"), count("removed")];
  if (added + removed === 0) return "No changes yet";
  const some = (n: number, what: string) => `${n} ${n === 1 ? "line" : "lines"} ${what}`;
  if (removed === 0) return some(added, "added");
  if (added === 0) return some(removed, "removed");
  return `${some(added, "added")}, ${removed} removed`;
}
