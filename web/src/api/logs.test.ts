import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { followLog } from "./logs.ts";

class FakeSource {
  static readonly CLOSED = 2;
  static all: FakeSource[] = [];
  readyState = 1;
  onopen?: () => void;
  onmessage?: (message: { data: string }) => void;
  onerror?: () => void;
  constructor(readonly url: string) {
    FakeSource.all.push(this);
  }
  close() {
    this.readyState = 2;
  }
}

const said: string[] = [];
let close: () => void;
const last = () => FakeSource.all.at(-1)!;

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("EventSource", FakeSource);
  FakeSource.all = [];
  said.length = 0;
  close = followLog("nas", "a b.container", {
    begin: () => said.push("begin"),
    lines: (lines) => said.push(...lines.map((line) => line.message)),
    failed: (message) => said.push(message),
  });
});

afterEach(() => {
  close();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("a refused log is asked for again", async () => {
  expect(last().url).toBe("/api/machines/nas/units/a%20b.container/logs");
  // The browser retries this one itself.
  last().onerror?.();
  await vi.advanceTimersByTimeAsync(10_000);
  expect(FakeSource.all).toHaveLength(1);

  last().close();
  last().onerror?.();
  await vi.advanceTimersByTimeAsync(10_000);
  expect(FakeSource.all).toHaveLength(2);
  last().onopen?.();
  last().onmessage?.({ data: '{"type":"lines","lines":[{"message":"hi"}]}' });
  expect(said).toEqual(["begin", "hi"]);
});

test("a failure is final", async () => {
  last().onmessage?.({ data: '{"type":"failed","message":"gone"}' });
  expect(last().readyState).toBe(FakeSource.CLOSED);
  await vi.advanceTimersByTimeAsync(10_000);
  expect(FakeSource.all).toHaveLength(1);
  expect(said).toEqual(["gone"]);
});

test("nothing is opened after closing", async () => {
  last().close();
  last().onerror?.();
  close();
  await vi.advanceTimersByTimeAsync(10_000);
  expect(FakeSource.all).toHaveLength(1);
});
