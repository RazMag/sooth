import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { listen, type Stream } from "./events.ts";

class FakeSource {
  static readonly CLOSED = 2;
  static all: FakeSource[] = [];
  readyState = 1;
  onmessage?: (message: { data: string }) => void;
  onerror?: () => Promise<void>;
  constructor() {
    FakeSource.all.push(this);
  }
  close() {
    this.readyState = 2;
  }
}

const page = Object.assign(new EventTarget(), { hidden: false });
const said: string[] = [];
let stream: Stream;
let session: () => Promise<Response>;

const last = () => FakeSource.all.at(-1)!;
const wake = (hidden: boolean) => {
  page.hidden = hidden;
  page.dispatchEvent(new Event("visibilitychange"));
};

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("EventSource", FakeSource);
  vi.stubGlobal("document", page);
  vi.stubGlobal("fetch", () => session());
  session = async () => new Response(null, { status: 204 });
  FakeSource.all = [];
  said.length = 0;
  stream = listen({
    event: (event) => said.push(event.type),
    lost: () => said.push("lost"),
    loggedOut: () => said.push("loggedOut"),
  });
});

afterEach(() => {
  stream.close();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("a broken connection is opened again", async () => {
  last().onmessage?.({ data: '{"type":"snapshot","machines":[]}' });
  // The browser retries this one itself.
  await last().onerror?.();
  await vi.advanceTimersByTimeAsync(10_000);
  expect(FakeSource.all).toHaveLength(1);

  last().close();
  await last().onerror?.();
  await vi.advanceTimersByTimeAsync(10_000);
  expect(FakeSource.all).toHaveLength(2);
  expect(said).toEqual(["snapshot", "lost", "lost"]);
});

test("it's tried again while the server is away", async () => {
  session = () => Promise.reject(new TypeError("no network"));
  last().close();
  await last().onerror?.();
  await vi.advanceTimersByTimeAsync(10_000);
  expect(FakeSource.all).toHaveLength(2);
});

test("it ends with the login", async () => {
  const body = { code: "notLoggedIn", message: "please log in", details: null };
  session = async () => Response.json(body, { status: 401 });
  last().close();
  await last().onerror?.();
  await vi.advanceTimersByTimeAsync(10_000);
  expect(FakeSource.all).toHaveLength(1);
  expect(said).toEqual(["lost", "loggedOut"]);
});

test("a page that slept for long begins again", async () => {
  wake(true);
  await vi.advanceTimersByTimeAsync(5_000);
  wake(false);
  expect(FakeSource.all).toHaveLength(1);
  wake(true);
  await vi.advanceTimersByTimeAsync(120_000);
  wake(false);
  expect(FakeSource.all).toHaveLength(2);
  expect(FakeSource.all[0]?.readyState).toBe(2);
});
