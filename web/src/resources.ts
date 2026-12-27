// What a machine has for its quadlets, and who uses it. No Svelte here.

import type { Machine, SavedLogin, Secret, Unit, Variable } from "./api/types.ts";
import { ago, nameOf } from "./status.ts";

export type ResourceKind = "secrets" | "variables" | "registries";

export interface Resource {
  kind: ResourceKind;
  machine: Machine;
  name: string;
  /** The quadlets that use it. */
  users: Unit[];
  /** In a word, why someone should look at it. */
  problem?: string;
  /** Which of these it is. None if it's used, but isn't there. */
  secret?: Secret;
  variable?: Variable;
  login?: SavedLogin;
}

interface Column {
  label: string;
  cell: (resource: Resource, now: number) => string;
  /** Where the problem is said instead. */
  problem?: boolean;
}

interface About {
  label: string;
  one: string;
  /** The button for another one. */
  add: string;
  /** If there are none. */
  what: string;
  columns: Column[];
}

/** In the order of the page. */
export const RESOURCES: Record<ResourceKind, About> = {
  secrets: {
    label: "Secrets",
    one: "secret",
    add: "Add secret",
    what: "Podman keeps passwords and keys as secrets, so that they aren't in your quadlets. A container gets one with Secret=.",
    columns: [{ label: "Changed", problem: true, cell: ({ secret }, now) => (secret ? ago(Date.parse(secret.changed), now) : "") }],
  },
  variables: {
    label: "Variables",
    one: "variable",
    add: "Add variable",
    what: "Systemd gives variables to all services of a machine. Quadlets use them as ${NAME}, for example for a version or a path.",
    columns: [
      { label: "Value", problem: true, cell: ({ variable }) => variable?.value ?? "" },
      { label: "Set by", cell: ({ variable }) => (variable ? setBy(variable) : "") },
    ],
  },
  registries: {
    label: "Registries",
    one: "login",
    add: "Sign in",
    what: "For private images, podman has to be signed in to their registry.",
    columns: [
      { label: "User", cell: ({ login }) => login?.user ?? "Not known" },
      { label: "After a restart", problem: true, cell: () => "Kept" },
    ],
  },
};
export const KINDS = Object.keys(RESOURCES) as ResourceKind[];

export const setBy = ({ file, ours }: Variable): string => (ours ? "Sooth" : (file ?? "The system"));

const text = new Intl.Collator("en", { numeric: true });

/** The host in front of an image's name. Without one podman may ask several. */
function registryOf(image: string): string {
  const [first, ...rest] = image.split("/");
  return rest.length > 0 && (/[.:]/.test(first!) || first === "localhost") ? image : `docker.io/${image}`;
}

/** Of all machines, by name. */
export function resources(kind: ResourceKind, machines: Machine[]): Resource[] {
  return machines
    .flatMap((machine) => ofMachine(kind, machine))
    .sort((a, b) => text.compare(a.name, b.name) || text.compare(a.machine.id, b.machine.id));
}

function ofMachine(kind: ResourceKind, machine: Machine): Resource[] {
  const { supplies, units } = machine;
  // Then nobody knows what is missing either.
  if (!supplies) return [];
  if (kind === "registries") {
    return supplies.logins.map((login) => ({
      kind,
      machine,
      name: login.registry,
      login,
      problem: login.saved ? undefined : "Lost",
      users: units.filter(({ image }) => image && !image.endsWith(".image") && !image.endsWith(".build") && `${registryOf(image)}/`.startsWith(`${login.registry}/`)),
    }));
  }
  const users = Map.groupBy(
    units.flatMap((unit) => unit[kind].map((name) => ({ name, unit }))),
    ({ name }) => name,
  );
  const usersOf = (name: string) => users.get(name)?.map(({ unit }) => unit) ?? [];
  const there: Resource[] =
    kind === "secrets"
      ? supplies.secrets.map((secret) => ({ kind, machine, name: secret.name, secret, users: usersOf(secret.name) }))
      : supplies.variables.map((variable) => ({ kind, machine, name: variable.name, variable, users: usersOf(variable.name) }));
  const gone = new Set(units.flatMap((unit) => missing(machine, unit)[kind]));
  for (const one of there) if (gone.delete(one.name)) one.problem = "Not read yet";
  return [...there, ...[...gone].map((name) => ({ kind, machine, name, users: usersOf(name), problem: "Missing" }))];
}

/** What a quadlet needs and its machine doesn't have, as far as anyone knows. */
export function missing({ supplies }: Machine, unit: Unit): { secrets: string[]; variables: string[] } {
  if (!supplies || supplies.problem) return { secrets: [], variables: [] };
  const secrets = new Set(supplies.secrets.map(({ name }) => name));
  const variables = new Set(supplies.variables.filter(({ value }) => value !== null).map(({ name }) => name));
  return {
    secrets: unit.secrets.filter((name) => !secrets.has(name)),
    variables: unit.neededVariables.filter((name) => !variables.has(name)),
  };
}

/** Such as "jellyfin, sonarr and 3 more". */
export function names(units: Unit[], most = 3): string {
  const all = units.map(({ file }) => nameOf(file));
  const more = all.length - most;
  return more > 0 ? `${all.slice(0, most).join(", ")} and ${more} more` : all.join(", ").replace(/, ([^,]*)$/, " and $1");
}

/** What is wrong with one that has a problem, in a sentence. */
export function sentence({ kind, name, machine, users }: Resource): string {
  const [who, needs, uses] = [names(users), ...(users.length === 1 ? ["needs", "uses"] : ["need", "use"])];
  switch (kind) {
    case "secrets":
      return `${who} ${needs} the secret ${name}, which isn't on ${machine.id}.`;
    case "variables":
      return `${who} ${uses} the variable ${name}, which isn't set on ${machine.id}.`;
    case "registries":
      return `The login for ${name} on ${machine.id} is gone after a restart.`;
  }
}
