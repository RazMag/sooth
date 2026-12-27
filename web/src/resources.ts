// What a machine has for its quadlets, and who uses it. No Svelte here.

import type { Backup, Machine, Port, SavedLogin, Secret, Unit, Variable, Volume } from "./api/types.ts";
import { ago, nameOf } from "./status.ts";

export type ResourceKind = "volumes" | "ports" | "secrets" | "variables" | "registries";

/** Those that can be added here, without a quadlet. */
export type SupplyKind = Exclude<ResourceKind, "volumes" | "ports">;

export interface Resource {
  kind: ResourceKind;
  machine: Machine;
  /** Unlike all others of its kind on its machine. */
  name: string;
  /** What to call it instead, if that isn't good to read. */
  label?: string;
  /** The quadlets that use it. */
  users: Unit[];
  /** In a word, why someone should look at it. */
  problem?: string;
  /** Which of these it is. None if it's used, but isn't there. */
  secret?: Secret;
  variable?: Variable;
  login?: SavedLogin;
  volume?: Volume;
  /** The `.volume` that makes it. */
  quadlet?: Unit;
  /** A volume's backups, once they are known. */
  copies?: Copies;
  /** For a port: who opens it, and how. */
  opened?: Opened[];
}

export interface Copies {
  /** The newest first. */
  files: Backup[];
  /** Why nobody knows which there are. */
  problem?: Error;
  /** Such as "Backing up…". */
  doing?: string;
}

export interface Opened {
  unit: Unit;
  port: Port;
}

interface Column {
  label: string;
  cell: (resource: Resource, now: number) => string;
  /** What is said where there is no room for its label. */
  alone?: (resource: Resource, now: number) => string;
  /** Where the problem is said instead. */
  problem?: boolean;
}

interface About {
  label: string;
  one: string;
  /** The button for another one. None if that takes a quadlet. */
  add?: string;
  /** What it means that some have a problem. */
  mark: string;
  /** If there are none. */
  what: string;
  columns: Column[];
}

/** Whether one can add it here, without a quadlet. */
export const canAdd = (kind: ResourceKind): kind is SupplyKind => "add" in RESOURCES[kind];

/** In the order of the page. */
export const RESOURCES: Record<SupplyKind, About & { add: string }> & { volumes: About; ports: About } = {
  volumes: {
    label: "Volumes",
    one: "volume",
    mark: "",
    what: "Podman keeps the data of containers in volumes. Those without a name aren't listed: podman removes them with their container.",
    columns: [{ label: "Last backup", cell: (resource, now) => lastBackup(resource, now), alone: (resource, now) => lastBackup(resource, now, true) }],
  },
  ports: {
    label: "Ports",
    one: "port",
    mark: "used twice",
    what: "Quadlets open ports of their machine with PublishPort=. Two can't have the same one.",
    columns: [
      { label: "In the container", problem: true, cell: ({ opened = [] }) => [...new Set(opened.map(({ port }) => port.container))].join(", ") },
      { label: "Open on", cell: ({ opened = [] }) => [...new Set(opened.map(({ port }) => openOn(port)))].join(", ") },
    ],
  },
  secrets: {
    label: "Secrets",
    one: "secret",
    add: "Add secret",
    mark: "missing",
    what: "Podman keeps passwords and keys as secrets, so that they aren't in your quadlets. A container gets one with Secret=.",
    columns: [{ label: "Changed", problem: true, cell: ({ secret }, now) => (secret ? ago(Date.parse(secret.changed), now) : "") }],
  },
  variables: {
    label: "Variables",
    one: "variable",
    add: "Add variable",
    mark: "missing",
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
    mark: "lost at restart",
    what: "For private images, podman has to be signed in to their registry.",
    columns: [
      { label: "User", cell: ({ login }) => login?.user ?? "Not known" },
      { label: "After a restart", problem: true, cell: () => "Kept" },
    ],
  },
};
export const KINDS = Object.keys(RESOURCES) as ResourceKind[];

function lastBackup({ machine, volume, copies }: Resource, now: number, alone = false): string {
  if (!volume) return machine.supplies?.problem ? "Can't tell" : "Not made yet";
  if (!copies) return "";
  if (copies.doing) return copies.doing;
  if (copies.problem) return alone ? "Can't read its backups" : "Can't tell";
  const last = copies.files[0] && ago(copies.files[0].at, now);
  if (alone) return last ? `Backed up ${last}` : "No backup";
  return last ?? "Never";
}

export const setBy = ({ file, ours }: Variable): string => (ours ? "Sooth" : (file ?? "The system"));

export const openOn = ({ address }: Port): string => (address ? `Only ${address}` : "All addresses");

/** Two quadlets that want the same port have it in common. One that podman picks has no number yet. */
export const portName = ({ host, protocol, by, container }: Port): string => `${host ?? `${by}:${container}`}/${protocol}`;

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
  if (kind === "ports") return ports(machine);
  // Then nobody knows what is missing either.
  if (!supplies) return [];
  if (kind === "volumes") {
    const names = new Set([...supplies.volumes.map(({ name }) => name), ...units.flatMap((unit) => unit.volumes)]);
    return [...names].map((name) => {
      const all = units.filter((unit) => unit.volumes.includes(name));
      return {
        kind,
        machine,
        name,
        volume: supplies.volumes.find((one) => one.name === name),
        quadlet: all.find((unit) => unit.kind === "volume"),
        users: all.filter((unit) => unit.kind !== "volume"),
      };
    });
  }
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

function ports(machine: Machine): Resource[] {
  const units = new Map(machine.units.map((unit) => [unit.file, unit]));
  const known = (files: string[]) => files.flatMap((file) => units.get(file) ?? []);
  // A pod's ports are also listed for its members.
  const all = machine.units.flatMap((unit) => unit.ports.filter(({ by }) => by === unit.file).map((port) => ({ unit, port })));
  return [...Map.groupBy(all, ({ port }) => portName(port))].map(([name, opened]) => {
    const users = opened.flatMap(({ unit, port }) => {
      const answering = known(port.answering.map(({ file }) => file));
      return [...(answering.length > 0 ? answering : [unit]), ...known(port.clashes).filter((other) => !opened.some((o) => o.unit === other))];
    });
    return {
      kind: "ports",
      machine,
      name,
      label: opened[0]!.port.host === null ? "Random" : undefined,
      opened,
      users: [...new Set(users)],
      problem: opened.some(({ port }) => port.clashes.length > 0) ? "Used twice" : undefined,
    };
  });
}

/** What a quadlet needs and its machine doesn't have, as far as anyone knows. */
export function missing({ supplies }: Machine, unit: Unit): { secrets: string[]; variables: string[]; volumes: string[] } {
  // Podman makes a volume that isn't there, so none is ever missing.
  if (!supplies || supplies.problem) return { secrets: [], variables: [], volumes: [] };
  const secrets = new Set(supplies.secrets.map(({ name }) => name));
  const variables = new Set(supplies.variables.filter(({ value }) => value !== null).map(({ name }) => name));
  return {
    volumes: [],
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
    case "ports":
      return `${who} want the same port on ${machine.id}: ${name}.`;
    case "secrets":
      return `${who} ${needs} the secret ${name}, which isn't on ${machine.id}.`;
    case "variables":
      return `${who} ${uses} the variable ${name}, which isn't set on ${machine.id}.`;
    case "volumes":
      return "";
    case "registries":
      return `The login for ${name} on ${machine.id} is gone after a restart.`;
  }
}
