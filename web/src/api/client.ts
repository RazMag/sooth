// Requests to the server. No Svelte here.

import type {
  Action,
  ActionRequest,
  ActionResult,
  ActionsRequest,
  AddEnv,
  AddMachine,
  AddSync,
  Alerts,
  AlertTarget,
  Answers,
  ApiError,
  Author,
  BackUp,
  BackupEvent,
  BackupFile,
  BackupFolder,
  Backups,
  Brought,
  Check,
  CheckFile,
  CheckRequest,
  Committed,
  Create,
  EnvFiles,
  ErrorCode,
  FromV1,
  Generated,
  GitAccess,
  GitChange,
  GitSync,
  GitTarget,
  Happened,
  HostKey,
  ImageUpdates,
  InGit,
  LocalEdits,
  LogOut,
  LookInGit,
  MachineDefault,
  Move,
  Named,
  Place,
  PublicKey,
  RegistryLogin,
  Remove,
  RemoveEnv,
  RemoveFile,
  RemoveFolder,
  RemoveSync,
  RenameFolder,
  RenewEvent,
  RenewRequest,
  Restore,
  Save,
  SaveFile,
  SecretValue,
  SeriesCheck,
  SetAlerts,
  SetAtBoot,
  SetAuthor,
  SetChecks,
  SetGitAccess,
  SetPassword,
  SetSync,
  Settings,
  SettleEdits,
  SetUpdateTimer,
  SetValue,
  SshAddress,
  Suggestion,
  Switch,
  SwitchEvent,
  SwitchRequest,
  SyncKey,
  Tested,
  Timer,
  TrustKey,
  UnitDetails,
  UnitLook,
  UnitName,
  UpdateSuggestion,
  Usage,
  VolumeSize,
  WantedUpdates,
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

const machinePath = (machine: string) => `/api/machines/${encodeURIComponent(machine)}`;

/** Where a unit is in the API. */
export const unitPath = (machine: string, file: string) =>
  `${machinePath(machine)}/units/${encodeURIComponent(file)}`;

export async function unitDetails(machine: string, file: string): Promise<UnitDetails> {
  return (await call("GET", unitPath(machine, file))).json();
}

/** What a text would do. Writes nothing. */
export async function checkUnit(machine: string, file: string, text: string, place: Place): Promise<Check> {
  const body = { text, place } satisfies CheckRequest;
  return (await call("POST", `${unitPath(machine, file)}/check`, body)).json();
}

/** For changes to files that can come from git. Only then there is a message, and what
 *  comes back is the commit. It's pushed, but the machine doesn't have it yet. */
async function change(method: string, path: string, body: unknown): Promise<Committed | undefined> {
  const answer = await call(method, path, body);
  return answer.status === 200 ? ((await answer.json()) as Committed) : undefined;
}

/** `hash` is that of the text it's based on. Fails with `conflict` if the file
 *  has another one by now. */
export const saveUnit = (machine: string, file: string, text: string, hash: string, message?: string) =>
  change("PUT", unitPath(machine, file), { text, hash, message } satisfies Save);

/** A container's quadlet, and what it would be if it said that it answers on this port, or
 *  didn't. Writes nothing. */
export async function suggestAnswer(machine: string, file: string, port: string, answers: boolean): Promise<Suggestion> {
  return (await call("POST", `${unitPath(machine, file)}/answers`, { port, answers } satisfies Answers)).json();
}

/** Fails with `exists` if the name is taken. */
export const createUnit = (machine: string, unit: Create) =>
  change("POST", `${machinePath(machine)}/units`, unit);

/** What systemd says about it now. */
export async function lookAt(machine: string, file: string): Promise<UnitLook> {
  return (await call("GET", `${unitPath(machine, file)}/look`)).json();
}

/** The service that podman made of a quadlet. */
export async function generatedService(machine: string, file: string): Promise<Generated> {
  return (await call("GET", `${unitPath(machine, file)}/generated`)).json();
}

/** A quadlet, and what it would be if it started at boot, or didn't. Writes nothing. */
export async function suggestAtBoot(machine: string, file: string, on: boolean): Promise<Suggestion> {
  return (await call("POST", `${unitPath(machine, file)}/boot`, { on } satisfies SetAtBoot)).json();
}

/** What happened on a machine in the last days, the newest first. */
export async function machineActivity(machine: string): Promise<Happened[]> {
  return (await call("GET", `${machinePath(machine)}/activity`)).json();
}

export const moveUnit = (machine: string, file: string, folder: string, hash: string, message?: string) =>
  change("POST", `${unitPath(machine, file)}/move`, { folder, hash, message } satisfies Move);

/** Stops it first. Fails with `inUse` if other quadlets need it. `own` is for
 *  what is only about it, as `UnitDetails` lists it. */
export const removeUnit = (machine: string, file: string, hash: string, own: boolean, message?: string) =>
  change("DELETE", unitPath(machine, file), { hash, own, message } satisfies Remove);

export async function envFiles(machine: string, file: string): Promise<EnvFiles> {
  return (await call("GET", `${unitPath(machine, file)}/env`)).json();
}

/** Writes the env file and the line for it. `hash` is the quadlet's. */
export const addEnv = (machine: string, file: string, text: string, hash: string) =>
  call("POST", `${unitPath(machine, file)}/env`, { text, hash } satisfies AddEnv);

/** Removes the line for it, and the file if nothing else uses it. */
export const removeEnv = (machine: string, file: string, env: RemoveEnv) =>
  call("DELETE", `${unitPath(machine, file)}/env`, env);

/** What a drop-in or an env file would do. */
export async function checkFile(machine: string, file: CheckFile): Promise<Check> {
  return (await call("POST", `${machinePath(machine)}/files/check`, file)).json();
}

/** Writes a drop-in or an env file. */
export const saveFile = (machine: string, file: SaveFile) => change("PUT", `${machinePath(machine)}/files`, file);

/** The drop-ins for many quadlets of a machine. */
export async function machineDefaults(machine: string): Promise<MachineDefault[]> {
  return (await call("GET", `${machinePath(machine)}/defaults`)).json();
}

/** What a machine starts by the clock. */
export async function machineTimers(machine: string): Promise<Timer[]> {
  return (await call("GET", `${machinePath(machine)}/timers`)).json();
}

/** The folders of a machine that come from git, and how that went last. */
/** What sooth 1 has left there that nothing goes by any more. */
export async function leftFromV1(machine: string): Promise<FromV1> {
  return (await call("GET", `${machinePath(machine)}/v1`)).json();
}

export async function machineSyncs(machine: string): Promise<GitSync[]> {
  return (await call("GET", `${machinePath(machine)}/syncs`)).json();
}

/** It doesn't run yet. Fails with `exists` if there is something in the folder. */
export const addSync = (machine: string, sync: AddSync) => call("POST", `${machinePath(machine)}/syncs`, sync);

const syncPath = (machine: string, file: string) => `${machinePath(machine)}/syncs/${encodeURIComponent(file)}`;

/** Counts from the next run on. */
export const setSync = (machine: string, file: string, sync: SetSync) => call("PUT", syncPath(machine, file), sync);

/** Answers when it's over, or after a while. What went wrong is in `machineSyncs`, unless
 *  it couldn't even begin. */
export const runSync = (machine: string, file: string) => call("POST", `${syncPath(machine, file)}/run`);

/** With `containers` those in the folder are stopped, and it goes from the quadlets. */
export const removeSync = (machine: string, file: string, containers: boolean) =>
  call("DELETE", syncPath(machine, file), { containers } satisfies RemoveSync);

/** The half of a key that the git server gets. A new one is made on the machine, and
 *  kept there as this secret. */
export async function syncKey(machine: string, secret: string, isNew: boolean): Promise<string> {
  const found = await call("POST", `${machinePath(machine)}/syncs/key`, { secret, new: isNew } satisfies SyncKey);
  return ((await found.json()) as PublicKey).key;
}

/** What is known about new images. Doesn't wait for a registry: `checking` says if there is more to come. */
export async function imageUpdates(machine: string): Promise<ImageUpdates> {
  return (await call("GET", `${machinePath(machine)}/updates`)).json();
}

/** Asks the registries again, in the background. */
export const checkUpdates = (machine: string) => call("POST", `${machinePath(machine)}/updates/check`);

/** Has podman update all that it may, in the background. */
export const updateNow = (machine: string) => call("POST", `${machinePath(machine)}/updates/run`);

export const setUpdateTimer = (machine: string, on: boolean) =>
  call("PUT", `${machinePath(machine)}/updates/timer`, { on } satisfies SetUpdateTimer);

/** Whether a tag is the same image as the newest version it covers. */
export async function checkSeries(machine: string, file: string, tag: string): Promise<SeriesCheck> {
  return (await call("GET", `${unitPath(machine, file)}/series?${new URLSearchParams({ tag })}`)).json();
}

/** What a container's quadlet would be, or its `.image`. Writes nothing. */
export async function suggestUpdates(machine: string, file: string, wanted: WantedUpdates): Promise<UpdateSuggestion> {
  return (await call("POST", `${unitPath(machine, file)}/updates`, wanted)).json();
}

/** Whether a machine tells someone when something fails. */
export async function machineAlerts(machine: string): Promise<Alerts> {
  return (await call("GET", `${machinePath(machine)}/alerts`)).json();
}

/** Without `to` they go where they went, and only what belongs to them is written anew. */
export const setAlerts = (machine: string, to: AlertTarget | null) =>
  call("PUT", `${machinePath(machine)}/alerts`, { to } satisfies SetAlerts);

export const removeAlerts = (machine: string) => call("DELETE", `${machinePath(machine)}/alerts`);

/** Answers when the message was taken. */
export const testAlerts = (machine: string) => call("POST", `${machinePath(machine)}/alerts/test`);

/** Removes a drop-in. */
export const removeFile = (machine: string, { path, hash, message }: RemoveFile) =>
  change("DELETE", `${machinePath(machine)}/files`, { path, hash, message } satisfies RemoveFile);

/** What another name for a folder would do to its services. */
export async function checkFolder(machine: string, change: RenameFolder): Promise<Check> {
  return (await call("POST", `${machinePath(machine)}/folders/check`, change)).json();
}

export const renameFolder = (machine: string, change: RenameFolder) =>
  call("POST", `${machinePath(machine)}/folders/move`, change);

/** Works only for an empty one. */
export const removeFolder = (machine: string, folder: string) =>
  call("DELETE", `${machinePath(machine)}/folders`, { folder } satisfies RemoveFolder);

/** Comes back when it's over, or after a while if that takes long. Fails if the
 *  unit isn't well afterwards. */
export const act = (machine: string, file: string, action: Action) =>
  call("POST", `${unitPath(machine, file)}/actions`, { action } satisfies ActionRequest);

/** The same for several units, each of which is reported as soon as it's over. */
export async function* actOnAll(units: UnitName[], action: Action): AsyncGenerator<ActionResult> {
  yield* messages<ActionResult>(await call("POST", "/api/actions", { action, units } satisfies ActionsRequest));
}

/** Gives containers another tag, on any number of machines, and says how far each of them is. */
export async function* switchImages(switches: Switch[]): AsyncGenerator<SwitchEvent> {
  yield* messages<SwitchEvent>(await call("POST", "/api/updates/switch", { switches } satisfies SwitchRequest));
}

/** Gets the newest build of their images, and restarts those that run an older one. */
export async function* renewImages(units: UnitName[]): AsyncGenerator<RenewEvent> {
  yield* messages<RenewEvent>(await call("POST", "/api/updates/renew", { units } satisfies RenewRequest));
}

/** A machine's backups of volumes. */
export async function machineBackups(machine: string): Promise<Backups> {
  return (await call("GET", `${machinePath(machine)}/backups`)).json();
}

/** Copies volumes, and says how far it is. Who uses them is stopped meanwhile. */
export async function* backUp(machine: string, volumes: string[]): AsyncGenerator<BackupEvent> {
  yield* messages<BackupEvent>(await call("POST", `${machinePath(machine)}/backups`, { volumes } satisfies BackUp));
}

/** Puts a backup in the place of what is in its volume. */
export async function* restoreBackup(machine: string, backup: Restore): AsyncGenerator<BackupEvent> {
  yield* messages<BackupEvent>(await call("POST", `${machinePath(machine)}/backups/restore`, backup));
}

export const removeBackup = (machine: string, file: string) =>
  call("DELETE", `${machinePath(machine)}/backups`, { file } satisfies BackupFile);

/** Where backups go from now on. Null is the usual folder. */
export const setBackupFolder = (machine: string, folder: string | null) =>
  call("PUT", `${machinePath(machine)}/backups/folder`, { folder } satisfies BackupFolder);

/** In bytes. Null if it can't be told. Can take a while. */
export async function volumeSize(machine: string, volume: string): Promise<number | null> {
  const answer = await call("GET", `${machinePath(machine)}/volumes/${encodeURIComponent(volume)}/size`);
  return ((await answer.json()) as VolumeSize).size;
}

/** Those of an event stream, until it ends or the connection does. */
async function* messages<T>({ body }: Response): AsyncGenerator<T> {
  const reader = body!.pipeThrough(new TextDecoderStream()).getReader();
  let rest = "";
  for (;;) {
    const { done, value } = await reader.read().catch(() => ({ done: true, value: undefined }));
    if (done) return;
    const lines = (rest + value).split("\n");
    rest = lines.pop()!;
    for (const line of lines) if (line.startsWith("data:")) yield JSON.parse(line.slice(5)) as T;
  }
}

/** What these units take up now. */
export async function unitUsage(machine: string, files: string[]): Promise<Usage> {
  const query = new URLSearchParams(files.map((file) => ["file", file]));
  return (await call("GET", `${machinePath(machine)}/usage?${query}`)).json();
}

/** Tries all that sooth needs from a machine it may not have yet. That it can't
 *  connect is an answer, and nothing is thrown. */
export async function testMachine(ssh: string): Promise<Tested> {
  return (await call("POST", "/api/ssh/test", { ssh } satisfies SshAddress)).json();
}

/** The key a machine shows now. */
export async function hostKey(ssh: string): Promise<HostKey> {
  return (await call("POST", "/api/ssh/key", { ssh } satisfies SshAddress)).json();
}

export const trustKey = (ssh: string, fingerprint: string) =>
  call("PUT", "/api/ssh/key", { ssh, fingerprint } satisfies TrustKey);

/** Fails with `exists` if the name or the address is taken. */
export const addMachine = (machine: AddMachine) => call("POST", "/api/machines", machine);

/** Sooth forgets it. On the machine nothing changes. */
export const removeMachine = (machine: string) => call("DELETE", machinePath(machine));

/** Lets a machine's services run while nobody is logged in. */
export const enableLinger = (machine: string) => call("POST", `${machinePath(machine)}/linger`);

/** These are for secrets and for variables. Fails with `exists` if there is one. */
export const addValue = (machine: string, kind: "secrets" | "variables", value: SetValue) =>
  call("POST", `${machinePath(machine)}/${kind}`, value);

/** Nothing gets the new value before it's restarted. */
export const replaceValue = (machine: string, kind: "secrets" | "variables", value: SetValue) =>
  call("PUT", `${machinePath(machine)}/${kind}`, value);

/** Fails with `inUse` if a quadlet uses it. */
export const removeValue = (machine: string, kind: "secrets" | "variables", name: string) =>
  call("DELETE", `${machinePath(machine)}/${kind}`, { name } satisfies Named);

export async function secretValue(machine: string, name: string): Promise<string> {
  const found = await call("POST", `${machinePath(machine)}/secrets/value`, { name } satisfies Named);
  return ((await found.json()) as SecretValue).value;
}

/** Podman asks the registry, and keeps the login only if it's right. */
export const signIn = (machine: string, login: RegistryLogin) => call("POST", `${machinePath(machine)}/registries`, login);

export const signOut = (machine: string, registry: string) =>
  call("DELETE", `${machinePath(machine)}/registries`, { registry } satisfies LogOut);

/** Connects to a machine now. How that went is in the event stream by then. */
export const reconnect = (machine: string) =>
  call("POST", `${machinePath(machine)}/retry`);

export const logIn = (password: string) => call("POST", "/api/session", { password });
export const logOut = () => call("DELETE", "/api/session");

export async function settings(): Promise<Settings> {
  return (await call("GET", "/api/settings")).json();
}

/** Logs out all other browsers. Fails with `wrongPassword` if `old` isn't it. */
export const setPassword = (old: string, password: string) =>
  call("PUT", "/api/settings/password", { old, new: password } satisfies SetPassword);

/** For how many hours sooth goes by what a registry has said. */
export const setChecks = (hours: number) => call("PUT", "/api/settings/checks", { hours } satisfies SetChecks);

/** Who commits are made as. Null is what git has. */
export const setAuthor = (author: Author | null) => call("PUT", "/api/settings/author", { author } satisfies SetAuthor);

/** Waits until it's known how bringing a commit to that folder went. */
export async function broughtCommit({ machine, sync }: GitTarget, commit: string): Promise<Brought> {
  for (;;) {
    const answer = await call("GET", `${syncPath(machine, sync)}/commits/${commit}`);
    if (answer.status === 200) return answer.json();
  }
}

/** A file as the repository has it now, and whether sooth can push. */
export async function lookInGit(machine: string, path: string, removing = false): Promise<InGit> {
  return (await call("POST", `${machinePath(machine)}/commits/look`, { path, removing } satisfies LookInGit)).json();
}

/** The commits that changed a quadlet, newest first. */
export async function unitHistory(machine: string, file: string): Promise<GitChange[]> {
  return (await call("GET", `${unitPath(machine, file)}/history`)).json();
}

/** What was changed on the machine in a folder from git. */
export async function localEdits(machine: string, sync: string): Promise<LocalEdits> {
  return (await call("GET", `${syncPath(machine, sync)}/edits`)).json();
}

/** Commits them if there is a message, or discards them. Comes back once it's committed, or
 *  once the machine has synced without them. */
export const settleEdits = (machine: string, sync: string, edits: SettleEdits) =>
  change("POST", `${syncPath(machine, sync)}/edits`, edits);

/** Tries whether sooth can push. */
export async function gitAccess(machine: string, sync: string): Promise<GitAccess> {
  return (await call("GET", `${syncPath(machine, sync)}/access`)).json();
}

export const setGitAccess = (machine: string, sync: string, access: SetGitAccess) =>
  call("PUT", `${syncPath(machine, sync)}/access`, access);
