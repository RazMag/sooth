// Requests to the server. No Svelte here.

import type {
  Action, ActionRequest, ActionResult, ActionsRequest, ApiError, Check, CheckRequest, Create, ErrorCode,
  Move, Place, Remove, Save, UnitDetails, UnitName, Usage,
} from "./types.ts";

/** An answer that isn't a success, or none at all. */
export class Problem extends Error {
  constructor(
    /** `noAnswer` if the server couldn't be reached. */
    readonly code: ErrorCode | "noAnswer",
    message: string,
    /** What it holds depends on the code. */
    readonly details?: unknown,
  ) {
    super(message);
  }
}

async function call(method: string, path: string, body?: unknown): Promise<Response> {
  const headers: Record<string, string> = {};
  if (method !== "GET") headers["x-sooth-csrf"] = "1";
  if (body !== undefined) headers["content-type"] = "application/json";
  let response: Response;
  try {
    response = await fetch(path, { method, headers, body: JSON.stringify(body) });
  } catch {
    throw new Problem("noAnswer", "Can't reach sooth. Is it running?");
  }
  if (response.ok) return response;
  // A proxy in between answers in its own way.
  const error = (await response.json().catch(() => null)) as ApiError | null;
  if (!error?.code) throw new Problem("noAnswer", `Sooth didn't answer (${response.status}).`);
  throw new Problem(error.code, error.message, error.details);
}

export async function isLoggedIn(): Promise<boolean> {
  try {
    await call("GET", "/api/session");
    return true;
  } catch (e) {
    if (e instanceof Problem && e.code === "notLoggedIn") return false;
    throw e;
  }
}

/** Where a unit is in the API. */
export const unitPath = (machine: string, file: string) =>
  `/api/machines/${encodeURIComponent(machine)}/units/${encodeURIComponent(file)}`;

export async function unitDetails(machine: string, file: string): Promise<UnitDetails> {
  return (await call("GET", unitPath(machine, file))).json();
}

/** What a text would do. Writes nothing. */
export async function checkUnit(machine: string, file: string, text: string, place: Place): Promise<Check> {
  const body = { text, place } satisfies CheckRequest;
  return (await call("POST", `${unitPath(machine, file)}/check`, body)).json();
}

/** `hash` is that of the text it's based on. Fails with `conflict` if the file
 *  has another one by now. */
export const saveUnit = (machine: string, file: string, text: string, hash: string) =>
  call("PUT", unitPath(machine, file), { text, hash } satisfies Save);

/** Fails with `exists` if the name is taken. */
export const createUnit = (machine: string, unit: Create) =>
  call("POST", `/api/machines/${encodeURIComponent(machine)}/units`, unit);

export const moveUnit = (machine: string, file: string, folder: string, hash: string) =>
  call("POST", `${unitPath(machine, file)}/move`, { folder, hash } satisfies Move);

/** Stops it first. Fails with `inUse` if other quadlets need it. */
export const removeUnit = (machine: string, file: string, hash: string) =>
  call("DELETE", unitPath(machine, file), { hash } satisfies Remove);

/** Comes back when it's over, or after a while if that takes long. Fails if the
 *  unit isn't well afterwards. */
export const act = (machine: string, file: string, action: Action) =>
  call("POST", `${unitPath(machine, file)}/actions`, { action } satisfies ActionRequest);

/** The same for several units, each of which is reported as soon as it's over. */
export async function* actOnAll(units: UnitName[], action: Action): AsyncGenerator<ActionResult> {
  const { body } = await call("POST", "/api/actions", { action, units } satisfies ActionsRequest);
  const reader = body!.pipeThrough(new TextDecoderStream()).getReader();
  let rest = "";
  for (;;) {
    const { done, value } = await reader.read().catch(() => ({ done: true, value: undefined }));
    if (done) return;
    const lines = (rest + value).split("\n");
    rest = lines.pop()!;
    for (const line of lines) if (line.startsWith("data:")) yield JSON.parse(line.slice(5)) as ActionResult;
  }
}

/** What these units take up now. */
export async function unitUsage(machine: string, files: string[]): Promise<Usage> {
  const query = new URLSearchParams(files.map((file) => ["file", file]));
  return (await call("GET", `/api/machines/${encodeURIComponent(machine)}/usage?${query}`)).json();
}

/** Connects to a machine now. How that went is in the event stream by then. */
export const reconnect = (machine: string) =>
  call("POST", `/api/machines/${encodeURIComponent(machine)}/retry`);

export const logIn = (password: string) => call("POST", "/api/session", { password });
export const logOut = () => call("DELETE", "/api/session");
