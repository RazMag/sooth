// Fails if what a browser loads first has grown too large. The limits are in
// docs/v2-plan.md, section 6.
import { readFileSync } from "node:fs";
import { gzipSync } from "node:zlib";

const LIMIT_KB = 80;

const dist = new URL("../dist/", import.meta.url);
const html = readFileSync(new URL("index.html", dist), "utf8");
const scripts = [...html.matchAll(/(?:src|href)="\/([^"]+\.js)"/g)].map((m) => m[1]);
if (scripts.length < 2) throw new Error("can't find the scripts in dist/index.html");
const bytes = scripts.reduce((sum, f) => sum + gzipSync(readFileSync(new URL(f, dist))).length, 0);
const kb = bytes / 1000;
console.log(`JavaScript on first load: ${kb.toFixed(1)} KB of ${LIMIT_KB} KB, gzip`);
if (kb > LIMIT_KB) process.exit(1);
