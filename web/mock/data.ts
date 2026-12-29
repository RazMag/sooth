// Made-up machines for `just mock`. Each scenario is for looking at one side of
// the interface. All names and addresses are invented; keep it that way.

import type {
  ActiveState, Alerts, Backup, ContainerImage, ContainerTag, Facts, FromV1, GitSync, ImageUpdate, Kind, Link, LinkProblem, Port, Problem, SavedLogin, Timer, Unit, UnitState, Variable,
} from "../src/api/types.ts";
import { ALERT } from "../src/defaults.ts";
import { KINDS, SECTION } from "../src/templates.ts";

/** Which drop-ins it has is worked out from the files, and its ports, image and volumes from all quadlets. */
export interface MockUnit extends Omit<Unit, "dropIns" | "ports" | "volumes" | "onHostNetwork" | "runs" | "imageFrom"> {
  text: string;
  problems: Problem[];
  log: Log;
}

/** What a unit has to say: `chatty` until it stops, `unreadable` can't be asked. */
export type Log = "chatty" | "flood" | "quiet" | "silent" | "unreadable";

export interface MockSupplies {
  secrets?: { name: string; value: string; changed: string }[];
  /** Those that no container uses. The others are there if one of theirs has run. */
  volumes?: string[];
  problem?: string;
  logins?: SavedLogin[];
  variables?: Variable[];
}

export interface MockMachine {
  id: string;
  /** How to get there: `me@` and its name if it isn't said. */
  ssh?: string;
  link: Link;
  facts: Facts | null;
  units: MockUnit[];
  /** Folders without a quadlet, besides those that have one. */
  emptyFolders?: string[];
  /** Drop-ins and env files, by their path. */
  files?: Record<string, string>;
  /** None if it isn't said. */
  supplies?: MockSupplies;
  /** Off if it isn't said. */
  alerts?: Alerts;
  /** None if it isn't said. */
  timers?: Timer[];
  backups?: MockBackups;
  /** Each has a quadlet too: see `syncUnit`. */
  syncs?: MockSync[];
  /** Podman's own updates are off if it isn't said, and have never run. */
  updates?: MockUpdates;
  /** What sooth 1 has left, until it's set up again. */
  v1?: FromV1;
  /** Goes offline and comes back, over and over. */
  drops?: boolean;
  /** What is found when it's tried by hand for the second time, or once its key
   *  is trusted. */
  solved?: Facts;
}

/** Its timer is worked out from `at`, and there is none without. */
export type MockSync = Omit<GitSync, "timer" | "asked"> & { at?: string };

/** The next one is in a while, whenever that is asked. */
export function timerOf({ file, folder, at }: MockSync): Timer | null {
  const name = file.replace(/\.container$/, "");
  const next = Date.now() + 3 * 60_000;
  return at === undefined ? null : timer(name, `${name}.service`, { description: `Sync ${folder} from git`, waitsFor: [{ what: "calendar", at }], next, last: next - 5 * 60_000 });
}

/** The quadlet of a sync. */
export const syncUnit = ({ file, folder, remote, branch, path, secret }: MockSync): MockUnit =>
  unit(`sooth/${file}`, SYNC_IMAGE, {
    state: STOPPED,
    text: `# Made by sooth. Brings the folder ${folder} up to date from git, also without sooth.
[Unit]
Description=Sync ${folder} from git

[Container]
Image=${SYNC_IMAGE}
Pull=newer
Environment=SYNC_FOLDER=${folder}
Environment=SYNC_REMOTE=${remote}
Environment=SYNC_BRANCH=${branch}
${path && `Environment=SYNC_PATH=${path}\n`}${secret ? `Secret=${secret},type=mount,target=${remote.startsWith("http") ? "git-token" : "git-key"}\n` : ""}
[Service]
Type=oneshot
`,
  });
const SYNC_IMAGE = "ghcr.io/razmag/sooth-sync:edge";
export const EVERY_5 = "*-*-* *:00/5:00";

export const commit = (id: string, subject: string, hours: number): GitSync["commit"] => ({
  id: id.repeat(8).slice(0, 40), subject, time: Date.now() - hours * HOUR, since: Date.now() - (hours - 0.05) * HOUR,
});

export interface MockBackups {
  /** If it isn't the usual one. */
  folder?: string;
  problem?: string;
  files?: Backup[];
}

export const copyOf = (volume: string, at: number, size: number): Backup => ({
  volume,
  at,
  size,
  file: `${volume}-${new Date(at).toISOString().slice(0, 19).replace(/:/g, "").replace("T", "-")}.tar`,
});

export interface MockUpdates {
  /** Podman came without its timer. */
  missing?: boolean;
  on?: boolean;
  startsAtBoot?: boolean;
  last?: { at: number; done: Record<string, ImageUpdate["done"]>; problem?: string };
  /** The files of those with a new image. */
  waiting?: string[];
  problem?: string;
}

const HOUR = 3_600_000;

/** What the registries have, for the images with a version. */
export const TAGS: Record<string, Partial<ContainerTag> & { stale?: boolean }> = {
  "docker.io/example/transcoder:2.1": { follow: [{ tag: "2", newest: "2.8" }] },
  "docker.io/restic/restic:0.18": { moves: true },
  "docker.io/gitea/act_runner:0.2": { moves: true },
  "docker.io/koenkk/zigbee2mqtt:2.1.3-alpine": {
    follow: [{ tag: "2.1-alpine", newest: "2.1.3-alpine" }, { tag: "2-alpine", newest: "2.7.0-alpine" }],
  },
  "docker.io/library/postgres:16": {
    upgrades: [{ tag: "18", newest: "18.1", moves: true }, { tag: "17", newest: "17.7", moves: true }],
  },
  // Its volume is too big to be backed up: see `backUp` in server.ts.
  "docker.io/library/eclipse-mosquitto:2": { upgrades: [{ tag: "3", newest: "3.0.1", moves: true }] },
  "docker.io/library/caddy:2": { upgrades: [{ tag: "3", newest: "3.0.2", moves: true }] },
  "ghcr.io/plausible/community-edition:v3": {
    upgrades: [{ tag: "v4", newest: "v4.1.0", moves: true }, { tag: "v4.1.0", newest: "v4.1.0", moves: false }],
  },
  "docker.io/example/library-scan:1.0.4": { follow: [{ tag: "1.0", newest: "1.0.9" }], stale: true },
};
/** What images say about themselves. What isn't here says nothing. */
export const IMAGES: Record<string, Partial<ContainerImage>> = {
  "docker.io/library/caddy:2": { version: "v2.11.9", page: { url: "https://github.com/caddyserver/caddy-docker/releases", releases: true }, health: "none" },
  "docker.io/library/postgres:16": { version: "16.10", page: { url: "https://hub.docker.com/_/postgres", releases: false } },
  "docker.io/jellyfin/jellyfin:10": { version: "10.11.4", health: "waits" },
  "docker.io/pihole/pihole:latest": { version: "2026.11.1", health: "ignored" },
  "docker.io/library/redis:7-alpine": { health: "none" },
};
/** Its download fails. */
export const NO_IMAGE = "ghcr.io/plausible/community-edition:v4";
/** Not to be had without a login. */
export const NO_TAGS = "registry.example.org/";

const timer = (name: string, starts: string, more: Partial<Timer>): Timer => ({
  name: `${name}.timer`,
  description: "",
  waitsFor: [],
  starts,
  active: "active",
  startsAtBoot: true,
  next: null,
  last: null,
  run: { active: "inactive", result: "success" },
  ...more,
});

/** The next time it's this late, so many days on. */
function clockTime(hour: number, minute: number, days = 0): number {
  const date = new Date();
  date.setHours(hour, minute, 0, 0);
  if (date.getTime() < Date.now()) date.setDate(date.getDate() + 1);
  date.setDate(date.getDate() + days);
  return date.getTime();
}

/** One of each kind. The dates are worked out when the mock is started. */
const timers = (): Timer[] => [
  timer("backup", "backup.service", {
    description: "Copy everything to the other house",
    waitsFor: [{ what: "calendar", at: "*-*-* 03:30:00" }],
    next: clockTime(3, 30),
    last: clockTime(3, 30, -1),
    run: { active: "failed", result: "exit-code" },
  }),
  timer("nextcloud-cron", "nextcloud.service", {
    description: "Nextcloud's own chores",
    waitsFor: [
      { what: "after", seconds: 120, since: "boot" },
      { what: "after", seconds: 300, since: "began" },
    ],
    next: Date.now() + HOUR / 20,
    last: Date.now() - HOUR / 30,
    startsAtBoot: false,
  }),
  timer("photos-index", "photos-index.service", {
    waitsFor: [{ what: "after", seconds: 86_400, since: "ended" }],
    last: Date.now() - HOUR / 4,
    run: { active: "activating", result: "success" },
  }),
  timer("podman-auto-update", "podman-auto-update.service", {
    description: "Podman auto-update timer",
    waitsFor: [{ what: "calendar", at: "*-*-* 00:00:00" }],
    next: clockTime(0, 0),
    last: clockTime(0, 0, -9),
  }),
  timer("old-report", "old-report.service", {
    waitsFor: [{ what: "calendar", at: "Mon..Fri *-*-* 07:00:00" }],
    active: "inactive",
    startsAtBoot: false,
  }),
];

/** What turns alerts on, as in `crates/host/src/alerts.rs`. */
export const alertFiles = (): Record<string, string> =>
  Object.fromEntries(
    KINDS.map(({ kind }) => [
      `${kind}.d/${ALERT}`,
      "# Written by sooth: tells you when one of these fails.\n[Unit]\nOnFailure=sooth-alert@%n.service\n",
    ]),
  );

export const facts = (hostname: string, more: Partial<Facts> = {}): Facts => ({
  hostname,
  user: "me",
  system: "Debian GNU/Linux 13 (trixie)",
  podman: "5.4.2",
  systemd: "257",
  generator: true,
  linger: true,
  selinux: false,
  ...more,
});

export const offline = (problem: LinkProblem, message: string, hours = 0.2): Link => ({
  state: "offline",
  since: Date.now() - hours * HOUR,
  problem,
  message,
});

const state = (active: ActiveState, sub: string, loaded = true): UnitState => ({ active, sub, loaded });
const RUNNING = state("active", "running");
const STOPPED = state("inactive", "dead");
const FAILED = state("failed", "failed");

interface More {
  state?: UnitState | null;
  /** The whole file, if the usual one won't do. */
  text?: string;
  problems?: Problem[];
  log?: Log;
}

/** What sooth reads from the text. */
export function about(text: string): Pick<MockUnit, "pod" | "autoUpdate" | "secrets" | "variables" | "neededVariables" | "syncs"> {
  const all = (key: string) => valuesOf(text, key);
  const secrets = [...new Set(all("Secret").map((value) => value.split(",")[0]!))].sort();
  const variables = [...new Set([...text.matchAll(/\$\{(\w+)\}/g)].map((found) => found[1]!))].sort();
  const autoUpdate = all("AutoUpdate").at(-1) === "registry" ? "registry" : null;
  const syncs = /^Environment=SYNC_FOLDER=(.*)$/m.exec(text)?.[1] ?? null;
  return { syncs, pod: all("Pod")[0] ?? null, autoUpdate, secrets, variables, neededVariables: variables };
}

const valuesOf = (text: string, key: string) =>
  [...text.matchAll(new RegExp(`^${key}=(.*)$`, "gm"))].map((found) => found[1]!);

/** What the images that are there say. */
const EXPOSED: Record<string, string[]> = {
  "docker.io/library/nextcloud:31-apache": ["80/tcp"],
  "docker.io/library/postgres:16": ["5432/tcp"],
};

const portOf = (value: string) => (value.includes("/") ? value : `${value}/tcp`);

/** By the names podman has for them. */
export function volumesOf(units: MockUnit[], unit: MockUnit): string[] {
  const made = (one: MockUnit) => valuesOf(one.text, "VolumeName")[0] ?? `systemd-${one.file.replace(/\.volume$/, "")}`;
  if (unit.kind === "volume") return [made(unit)];
  const sources = valuesOf(unit.text, "Volume").filter((value) => /^\w/.test(value)).map((value) => value.split(":")[0]!);
  return sources.flatMap((source) => {
    if (!source.endsWith(".volume")) return source;
    const other = units.find(({ file }) => file === source);
    return other ? made(other) : [];
  });
}

/** Without ranges and variables. */
export function portsOf(units: MockUnit[], unit: MockUnit): Pick<Unit, "ports" | "onHostNetwork"> {
  const onHost = (one: MockUnit): boolean =>
    valuesOf(one.text, "Network").includes("host") || units.some((pod) => pod.file === one.pod && onHost(pod));
  const says = (one: MockUnit) => valuesOf(one.text, "ExposeHostPort").map(portOf);
  const opened = (one: MockUnit): Port[] => {
    const hostNetwork = onHost(one);
    const port = { by: one.file, hostNetwork, answering: [], clashes: [] };
    if (hostNetwork) {
      return says(one).map((value) => {
        const [container, protocol] = value.split("/") as [string, string];
        return { ...port, host: container, address: null, container, protocol };
      });
    }
    return valuesOf(one.text, "PublishPort").map((value) => {
      const [rest, protocol] = portOf(value).split("/") as [string, string];
      const [container, host = null, address = null] = rest.split(":").reverse() as [string, string?, string?];
      const inside = `${container}/${protocol}`;
      const members = units.filter(({ pod }) => pod === one.file);
      const declared = members.filter((member) => says(member).includes(inside));
      const answering = declared.length > 0 ? declared : members.filter(({ image }) => EXPOSED[image ?? ""]?.includes(inside));
      return { ...port, host, address, container, protocol, answering: answering.map(({ file }) => ({ file, declared: declared.length > 0 })) };
    });
  };
  const all = units.flatMap(opened);
  const ports = all.filter(({ by, answering }) => by === unit.file || answering.some(({ file }) => file === unit.file));
  const rivals = (port: Port) =>
    all.filter(
      (other) =>
        port.host !== null &&
        other.by !== port.by &&
        other.host === port.host &&
        other.protocol === port.protocol &&
        (!other.address || !port.address || other.address === port.address),
    );
  return {
    ports: ports.map((port) => ({ ...port, clashes: [...new Set(rivals(port).map(({ by }) => by))] })),
    onHostNetwork: onHost(unit),
  };
}

/** A container with a line or two of its own. */
const having = (image: string, lines: string) =>
  `[Container]\nImage=${image}\n${lines}\n\n[Install]\nWantedBy=default.target\n`;

/** `path` is the folder and the file. */
export function unit(path: string, image: string | null, more: More = {}): MockUnit {
  const cut = path.lastIndexOf("/");
  const file = path.slice(cut + 1);
  const kind = file.slice(file.lastIndexOf(".") + 1) as Kind;
  const stem = file.slice(0, file.lastIndexOf("."));
  const ending = kind === "container" || kind === "kube" ? "" : `-${kind}`;
  const plain = `[Unit]
Description=${stem}

[${SECTION[kind]}]
${image ? `Image=${image}\n` : ""}
[Install]
WantedBy=default.target
`;
  return {
    file,
    folder: path.slice(0, Math.max(cut, 0)),
    kind,
    service: `${stem}${ending}.service`,
    image,
    ...about(more.text ?? plain),
    state: more.state !== undefined ? more.state : ["container", "kube", "pod"].includes(kind) ? RUNNING : state("active", "exited"),
    text: more.text ?? plain,
    problems: more.problems ?? [],
    log: more.log ?? "quiet",
  };
}

const daysAgo = (days: number) => new Date(Date.now() - days * 24 * HOUR).toISOString();
const CERTIFICATE = `-----BEGIN PRIVATE KEY-----\n${"TWFkZSB1cCwgYW5kIG5vdCBhIGtleSBhdCBhbGwu\n".repeat(6)}-----END PRIVATE KEY-----\n`;

const JELLYFIN = `# Films and series. The library is on the big disk.
[Unit]
Description=Jellyfin media server
After=network-online.target

[Container]
Image=docker.io/jellyfin/jellyfin:10
AutoUpdate=registry
PublishPort=8096:8096
Volume=jellyfin-config.volume:/config
Volume=/srv/storage/media/films-and-series/with-a-rather-long-path/library:/media:ro,rslave
Environment=TZ=Europe/Berlin
EnvironmentFile=./jellyfin.env
Environment=JELLYFIN_PublishedServerUrl=https://films.example.org
Secret=jellyfin-api-key,type=env,target=API_KEY
HealthCmd=curl --fail \\
  # Only answers from inside.
  http://localhost:8096/health \\

  || exit 1
Notify=healthy

[Service]
Restart=on-failure
TimeoutStartSec=300

[Install]
WantedBy=default.target
`;

const BROKEN = `[Unit]
Description=Home automation

[Container]
Image=ghcr.io/home-assistant/home-assistant:stable
Network=host
this line has no equals sign
Volume=/srv/home:/config

[Service
Restart=always
`;

const LONG = "registry.example.org/some-team/with-a-long-name/and-an-image-with-a-long-name-too:2026.12.24-alpine";

/** One that is fine, one whose newest commit is refused, one that can't get to its
 *  repository, one that nothing starts by itself, one with a file that was edited on the machine. */
const nasSyncs = (): MockSync[] => [
  {
    file: "infra-sync.container", folder: "infra", remote: "git@git.example.org:me/quadlets.git", branch: "main", path: "machines/nas/infra",
    secret: "infra-sync-key", at: EVERY_5, commit: commit("4f2c9ab", "Give the proxy more memory", 5), failures: [],
  },
  {
    file: "monitoring-sync.container", folder: "monitoring", remote: "https://git.example.org/me/monitoring.git", branch: "main", path: "",
    secret: null, at: EVERY_5, commit: commit("91d07e3", "Keep metrics for a year", 210),
    failures: [{
      step: "check", commit: "c3b8f15".repeat(8).slice(0, 40), since: Date.now() - 1.4 * HOUR, again: false, edited: [],
      reason: 'grafana.container: converting "grafana.container": unsupported key \'PublishPorts\' in group \'Container\' in /home/me/.config/containers/systemd/monitoring/grafana.container',
    }],
  },
  {
    file: "apps-notes-sync.container", folder: "apps/notes", remote: "git@gone.example.org:me/notes.git", branch: "main", path: "",
    secret: "infra-sync-key", at: "*-*-* *:00:00", commit: commit("07aa41c", "First version", 900),
    failures: [{
      step: "fetch", commit: null, since: Date.now() - 27 * HOUR, again: true, edited: [],
      reason: "ssh: connect to host gone.example.org port 22: No route to host\nfatal: Could not read from remote repository.\n\nPlease make sure you have the correct access rights\nand the repository exists.",
    }],
  },
  {
    file: "drafts-sync.container", folder: "drafts", remote: "https://git.example.org/me/drafts.git", branch: "try", path: "",
    secret: null, commit: null, failures: [],
  },
  {
    file: "sites-sync.container", folder: "sites", remote: "git@git.example.org:me/sites.git", branch: "main", path: "",
    secret: "infra-sync-key", at: EVERY_5, commit: commit("b52e1d0", "Pin the version, start after a reboot", 700),
    failures: [{
      step: "prepare", commit: null, since: Date.now() - 3 * HOUR, again: true, edited: ["blog.container"],
      reason: "files were changed on this machine: blog.container",
    }],
  },
];

/** A folder that several machines have from the same repository. */
const sharedSync = (at?: string): MockSync => ({
  file: "shared-sync.container", folder: "shared", remote: "git@git.example.org:me/quadlets.git", branch: "main", path: "shared",
  secret: "infra-sync-key", commit: commit("4f2c9ab", "Give the proxy more memory", 5), failures: [], ...(at && { at }),
});
const sharedUnits = (sync: MockSync): MockUnit[] => [
  syncUnit(sync),
  unit("shared/whoami.container", "docker.io/library/caddy:2"),
  unit("shared/uptime.container", "docker.io/example/uptime:1"),
];

/** Every state, and every kind of log. */
function nas(): MockMachine {
  const syncs = [...nasSyncs(), sharedSync(EVERY_5)];
  return {
    syncs,
    id: "nas",
    // Neither has been set up again.
    v1: {
      ports: [{ file: "nextcloud.container", port: "443/tcp" }],
      syncs: [{ folder: "cloud", remote: "git@git.example.org:me/cloud.git", branch: "main" }],
    },
    link: { state: "online" },
    facts: facts("nas"),
    emptyFolders: ["archive"],
    supplies: {
      volumes: ["old-wiki"],
      secrets: [
        { name: "backup-password", value: "made-up, too", changed: daysAgo(400) },
        { name: "caddy-origin-key", value: CERTIFICATE, changed: daysAgo(12) },
        { name: "cloud-db-password", value: "correct horse battery staple", changed: daysAgo(3) },
        { name: "infra-sync-key", value: CERTIFICATE, changed: daysAgo(90) },
        { name: "smtp-password-nobody-needs-any-more", value: "x", changed: daysAgo(900) },
      ],
      logins: [
        { registry: "ghcr.io", user: "me", session: false, saved: true },
        { registry: "registry.example.org/some-team", user: "deploy", session: true, saved: false },
      ],
      variables: [
        { name: "BACKUP_DIR", value: "/srv/storage/backup", file: "50-sooth.conf", ours: true },
        { name: "EDITOR", value: "vim", file: "10-mine.conf", ours: false },
        { name: "HOME", value: "/home/me", file: null, ours: false },
        { name: "OLD_DATA_DIR", value: "/srv/data", file: "50-sooth.conf", ours: true },
      ],
    },
    backups: {
      files: [
        copyOf("systemd-cloud-db", Date.now() - 5 * HOUR, 214e6),
        copyOf("systemd-jellyfin-config", Date.now() - 26 * HOUR, 1.31e9),
        copyOf("systemd-cloud-db", Date.now() - 9 * 24 * HOUR, 209e6),
        copyOf("old-wiki", Date.now() - 40 * 24 * HOUR, 48e3),
        copyOf("systemd-photos-that-nobody-has-any-more", Date.now() - 500 * 24 * HOUR, 38.4e9),
      ],
    },
    timers: timers(),
    updates: {
      on: true,
      last: {
        at: clockTime(0, 0, -1),
        done: { "jellyfin.container": "nothing", "caddy.container": "updated", "dns.container": "nothing", "nextcloud-redis.container": "rolledBack" },
      },
      waiting: ["jellyfin.container", "nextcloud-redis.container"],
    },
    alerts: { state: "on", to: { kind: "ntfy", host: "ntfy.sh", token: false }, curl: true },
    files: {
      ...alertFiles(),
      "sites/blog.env": "BLOG_TITLE=Made up\n",
      "sites/blog-local.env": "BLOG_PASSWORD=made-up\n",
      "media/jellyfin.env": "# Asked for once, by the setup.\nJELLYFIN_ADMIN=me\nJELLYFIN_PASSWORD=not a real one = really\n",
      "media/jellyfin.container.d/gpu.conf": "# The graphics card, for converting films.\n[Container]\nAddDevice=/dev/dri/renderD128\n",
      "container.d/50-limits.conf": "[Service]\nMemoryMax=4G\n",
      "media/jellyfin.container.d/50-limits.conf": "# Films take more than the others get.\n[Service]\nMemoryMax=8G\n",
      "network.d/dns.conf": "[Network]\nDNS=192.0.2.53\nDNS 192.0.2.54\n",
      "cloud/nextcloud-.container.d/log.conf": "[Container]\nLogDriver=journald\n",
      "cloud/db.env": "POSTGRES_USER=nextcloud\nPOSTGRES_PASSWORD=made-up\n",
      "cloud/redis.env": "REDIS_PASSWORD=made-up\n=nothing\n",
    },
    units: [
      ...nasSyncs().map(syncUnit),
      ...sharedUnits(sharedSync(EVERY_5)),
      unit("infra/proxy.container", "docker.io/library/traefik:3", { log: "chatty" }),
      unit("infra/proxy.network", null),
      unit("infra/internal/registry.container", "docker.io/library/registry:3"),
      unit("monitoring/grafana.container", "docker.io/grafana/grafana:12"),
      unit("monitoring/prometheus.container", "docker.io/prom/prometheus:v3"),
      unit("apps/notes/notes.container", "docker.io/example/notes:1"),
      unit("sites/blog.container", "docker.io/example/blog:3", {
        text: having("docker.io/example/blog:3", "Memory=512m\nEnvironmentFile=./blog.env ./blog-local.env"),
      }),
      unit("media/jellyfin.container", "docker.io/jellyfin/jellyfin:10", { text: JELLYFIN, log: "chatty" }),
      unit("media/sonarr.container", "lscr.io/linuxserver/sonarr:4", { state: state("activating", "start") }),
      unit("media/transcoder.container", "docker.io/example/transcoder:2.1", {
        log: "flood",
        text: having("docker.io/example/transcoder:2.1", "PublishPort=9000"),
      }),
      // Its series isn't kept up to date.
      unit("media/library-scan.container", "docker.io/example/library-scan:1.0.4", {
        state: state("active", "exited"),
      }),
      unit("media/jellyfin-config.volume", null),
      unit("home/assistant.container", "ghcr.io/home-assistant/home-assistant:stable", {
        state: state("inactive", "dead", false),
        text: BROKEN,
        problems: [
          { line: 7, message: "expected Key=Value, [Section] or a comment" },
          { line: 10, message: "this is not a valid section name" },
        ],
        log: "silent",
      }),
      // Fails again however often it's started: see `HOPELESS` in server.ts.
      unit("home/mosquitto.container", "docker.io/library/eclipse-mosquitto:2", {
        state: FAILED,
        text: having("docker.io/library/eclipse-mosquitto:2", "Volume=mosquitto-data:/mosquitto/data"),
      }),
      unit("home/zigbee2mqtt.container", "docker.io/koenkk/zigbee2mqtt:2.1.3-alpine", {
        // Never stays up: see `FLAKY` in server.ts.
        state: state("activating", "auto-restart"),
      }),
      unit("home/node-red.container", "docker.io/nodered/node-red:4", {
        state: state("deactivating", "stop-sigterm"),
      }),
      unit("home/worker@.container", "docker.io/example/worker:1", { state: null, log: "silent" }),
      unit("cloud/nextcloud.pod", null, {
        text: "[Pod]\nPublishPort=8443:443\nPublishPort=8081:80\nNetwork=cloud.network\n\n[Install]\nWantedBy=default.target\n",
      }),
      ...[
        ["nextcloud", "docker.io/library/nextcloud:31-apache", "./db.env\nVolume=nextcloud-html:/var/www/html"],
        ["nextcloud-db", "docker.io/library/postgres:16", "./db.env\nSecret=cloud-db-password,type=env,target=POSTGRES_PASSWORD\nVolume=cloud-db.volume:/var/lib/postgresql/data"],
        // It has a line podman can't read.
        ["nextcloud-redis", "docker.io/library/redis:7-alpine", "./redis.env\nAutoUpdate=registry"],
      ].map(([name, image, file]) =>
        unit(`cloud/${name}.container`, image!, { text: having(image!, `Pod=nextcloud.pod\nEnvironmentFile=${file}`), log: "chatty" }),
      ),
      unit("cloud/cloud-db.volume", null),
      unit("cloud/new-data.volume", null, { state: STOPPED }),
      unit("cloud/cloud.network", null),
      unit("cloud/office.kube", null, {
        text: "[Kube]\nYaml=office.yaml\nPublishPort=127.0.0.1:9980:9980\n",
      }),
      unit(
        "cloud/a-container-with-a-very-long-name-that-has-to-be-cut-somewhere.container",
        LONG,
        // The dns container has this port already.
        { state: STOPPED, text: having(LONG, "PublishPort=8053:8080") },
      ),
      unit("caddy.container", "docker.io/library/caddy:2", {
        log: "chatty",
        text: having("docker.io/library/caddy:2", "AutoUpdate=registry\nSecret=caddy-origin-key,target=/etc/origin.pem\nVolume=${HOME}/sites:/srv:ro"),
      }),
      unit("dns.container", "docker.io/pihole/pihole:latest", {
        text: having("docker.io/pihole/pihole:latest", "AutoUpdate=registry\nPublishPort=53:53\nPublishPort=53:53/udp\nPublishPort=8053:80\nEnvironmentFile=./dns.env\nEnvironmentFile=/etc/dns.env %t/dns.env"),
      }),
      unit("backup.container", "docker.io/restic/restic:0.18", {
        state: STOPPED,
        log: "unreadable",
        text: having("docker.io/restic/restic:0.18", "Secret=backup-password,target=/run/password\nVolume=${BACKUP_DIR}:/repo\nVolume=${BACKUP_SOURCE}:/data:ro"),
      }),
    ],
  };
}

function vps(): MockMachine {
  const sync = sharedSync(EVERY_5);
  return {
    syncs: [sync],
    id: "vps",
    link: { state: "online" },
    facts: facts("vps", { system: "Fedora CoreOS 43", podman: "5.7.0", systemd: "258", selinux: true }),
    v1: { ports: [{ file: "analytics.container", port: "8000/tcp" }], syncs: [] },
    // The disk isn't connected.
    backups: { folder: "/mnt/backup-disk/vps", problem: "there is no folder /mnt/backup-disk/vps" },
    supplies: {
      secrets: [{ name: "cloud-db-password", value: "another one", changed: daysAgo(30) }],
      logins: [{ registry: "ghcr.io", user: "me", session: true, saved: true }],
    },
    units: [
      ...sharedUnits(sync),
      unit("web/website.container", "ghcr.io/example/website:3", {
        log: "chatty",
        text: having("ghcr.io/example/website:3", "AutoUpdate=registry"),
      }),
      unit("web/analytics.container", "ghcr.io/plausible/community-edition:v3", {
        text: having("ghcr.io/plausible/community-edition:v3", "Network=host\nVolume=analytics:/data"),
      }),
      // In a folder of the same name as one on the other machine.
      unit("media/jellyfin.container", "docker.io/jellyfin/jellyfin:10", { state: STOPPED }),
      unit("caddy.container", "docker.io/library/caddy:2", { log: "chatty" }),
    ],
  };
}

function laptop(): MockMachine {
  const sync = sharedSync(EVERY_5);
  return {
    syncs: [sync],
    id: "laptop",
    link: offline("unreachable", "can't reach the machine: ssh: connect to host laptop port 22: No route to host", 50),
    facts: facts("laptop", { system: "Arch Linux", podman: "5.7.0", linger: false }),
    units: [
      ...sharedUnits(sync),
      unit("dev/gitea.container", "docker.io/gitea/gitea:1"),
      unit("dev/runner.container", "docker.io/gitea/act_runner:0.2", { state: FAILED }),
    ],
  };
}

const never = (id: string, problem: LinkProblem, message: string): MockMachine => ({
  id,
  link: offline(problem, message),
  facts: null,
  units: [],
});

const CHANGED = `\
@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@
@    WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!     @
@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@
IT IS POSSIBLE THAT SOMEONE IS DOING SOMETHING NASTY!
Someone could be eavesdropping on you right now (man-in-the-middle attack)!
It is also possible that a host key has just been changed.
The fingerprint for the ED25519 key sent by the remote host is
SHA256:2kPjV0dMzXh7CqGk0o8m3J1bVnT5yRrWcEw9sLxAeUo.
Please contact your system administrator.
Add correct host key in /home/me/.ssh/known_hosts to get rid of this message.
Offending ED25519 key in /home/me/.ssh/known_hosts:4
  remove with:
  ssh-keygen -f '/home/me/.ssh/known_hosts' -R 'reinstalled'
Host key for reinstalled has changed and you have requested strict checking.
Host key verification failed.`;

const APPS = ["web", "api", "db", "cache", "worker", "proxy", "metrics", "search", "queue", "mail"];

/** 1,500 units, the number the limits in docs/v2-plan.md are about. */
const many = (): MockMachine[] =>
  Array.from({ length: 6 }, (_, m) => ({
    id: `server-${m + 1}`,
    link: { state: "online" },
    facts: facts(`server-${m + 1}`),
    units: Array.from({ length: 250 }, (_, i) => {
      const app = APPS[i % 10]!;
      const project = `project-${Math.floor(i / 10) + 1}`;
      const now = i % 41 === 0 ? FAILED : i % 13 === 0 ? STOPPED : RUNNING;
      return unit(`${project}/${project}-${app}.container`, `registry.example.org/${app}:${(i % 9) + 1}`, {
        state: now,
      });
    }),
  }));

export const SCENARIOS = {
  /** Three machines, one of them away, with every state a container can have. */
  full: () => [nas(), vps(), laptop()],
  /** Every way in which a machine can be a problem. */
  trouble: () => [
    { ...vps(), id: "comes-and-goes", drops: true },
    laptop(),
    { ...never("new", "unknownKey", "this machine's key isn't known yet"), solved: facts("new") },
    never("reinstalled", "changedKey", CHANGED),
    never("locked", "loginRefused", "the machine refused the login: me@locked: Permission denied (publickey)."),
    {
      ...never("bare", "missingProgram", "systemd-stdio-bridge is missing on this machine"),
      solved: facts("bare"),
    },
    { id: "strict", link: { state: "online" }, facts: facts("strict", { linger: false }), syncs: [sharedSync()], units: sharedUnits(sharedSync()), timers: timers().slice(3), updates: { missing: true }, alerts: { state: "incomplete", to: { kind: "webhook", host: "wrong.example.org", token: true }, curl: true } },
    never("odd", "other", "systemd took longer than 30 s"),
    {
      id: "no-podman",
      link: { state: "online" },
      facts: facts("no-podman", { podman: null, generator: false }),
      supplies: { problem: "podman is missing on this machine" },
      alerts: { state: "off", to: null, curl: false },
      units: [unit("web.container", "docker.io/library/caddy:2", { state: state("inactive", "dead", false), log: "silent" })],
    },
  ],
  /** Right after installing it. */
  empty: () => [{ id: "local", link: { state: "online" }, facts: facts("local"), units: [] }],
  /** Nothing has answered yet, and never will. */
  connecting: () => ["local", "nas"].map((id) => ({ id, link: { state: "connecting" }, facts: null, units: [] })),
  many,
} satisfies Record<string, () => MockMachine[]>;

export type Scenario = keyof typeof SCENARIOS;
