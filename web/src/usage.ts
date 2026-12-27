// What a unit takes up, in words. No Svelte here.

import type { Port, UnitUsage } from "./api/types.ts";

export interface Reading {
  memory: number | null;
  /** Of one processor core, so it can be over 100. Null until there are two readings. */
  cpu: number | null;
  since: number | null;
}

/** An earlier reading is good for comparing for this long, in milliseconds. */
const FRESH = 20_000;

export interface Before {
  at: number;
  cpu: number;
}

/** systemd only counts, so how busy a unit is takes two readings. */
export function reading(usage: UnitUsage, at: number, before: Before | undefined): Reading {
  let cpu: number | null = null;
  if (usage.cpu !== null && before) {
    const [time, work] = [at - before.at, usage.cpu - before.cpu];
    // It counts from 0 again after a restart.
    if (time > 0 && time < FRESH && work >= 0) cpu = (work / 1_000 / time) * 100;
  }
  return { cpu, memory: usage.memory, since: usage.since };
}

export function percent(cpu: number): string {
  return `${cpu < 9.95 ? cpu.toFixed(1) : Math.round(cpu)} %`;
}

export function bytes(count: number): string {
  if (count < 1e5) return `${Math.ceil(count / 1_000)} KB`;
  let [number, unit] = [count / 1e6, "MB"];
  if (number >= 999.5) [number, unit] = [number / 1_000, "GB"];
  if (number >= 999.5) [number, unit] = [number / 1_000, "TB"];
  return `${number < 9.95 ? number.toFixed(1) : Math.round(number)} ${unit}`;
}

export function uptime(since: number, now: number): string {
  const minutes = Math.floor((now - since) / 60_000);
  // Clocks differ a little between machines.
  if (minutes < 1) return "< 1 min";
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} h`;
  const days = Math.floor(hours / 24);
  return `${days} ${days === 1 ? "day" : "days"}`;
}

/** As short as it can be: what one would type behind the machine's name. */
export function shortPorts(ports: Port[]): string {
  const each = ports.map(
    ({ host, protocol }) => (host ?? "random") + (protocol === "tcp" ? "" : `/${protocol}`),
  );
  return [...new Set(each)].join(", ");
}

export function longPorts(ports: Port[]): string {
  const each = ports.map((p) => `${p.host ?? "random"} → ${p.container}/${p.protocol}`);
  return each.join("\n");
}
