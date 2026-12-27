import { expect, test } from "vitest";
import { bytes, longPorts, percent, reading, shortPorts, uptime } from "./usage.ts";

const usage = (cpu: number | null) => ({ file: "a", cpu, memory: 5, since: 1 });

test("how busy it is takes two readings", () => {
  expect(reading(usage(1_000_000), 10_000, undefined).cpu).toBeNull();
  // Half a second of work in five.
  expect(reading(usage(1_500_000), 15_000, { at: 10_000, cpu: 1_000_000 }).cpu).toBeCloseTo(10);
  // Two cores.
  expect(reading(usage(10_000_000), 5_000, { at: 0, cpu: 0 }).cpu).toBeCloseTo(200);
  // Restarted meanwhile, too long ago, not counted, the same moment.
  expect(reading(usage(10), 15_000, { at: 10_000, cpu: 1_000 }).cpu).toBeNull();
  expect(reading(usage(10), 60_000, { at: 0, cpu: 0 }).cpu).toBeNull();
  expect(reading(usage(null), 15_000, { at: 10_000, cpu: 0 }).cpu).toBeNull();
  expect(reading(usage(10), 10_000, { at: 10_000, cpu: 0 }).cpu).toBeNull();
});

test("numbers stay short", () => {
  expect([0, 0.04, 9.94, 9.96, 250].map(percent)).toEqual(["0.0 %", "0.0 %", "9.9 %", "10 %", "250 %"]);
  expect([400_000, 9_960_000, 512e6, 999.6e6, 1.25e9, 32e9].map(bytes)).toEqual([
    "0.4 MB", "10 MB", "512 MB", "1.0 GB", "1.3 GB", "32 GB",
  ]);
  expect([0, 512, 999_999, 1.5e12].map(bytes)).toEqual(["0 KB", "1 KB", "1.0 MB", "1.5 TB"]);
  const minute = 60_000;
  const up = (minutes: number) => uptime(0, minutes * minute);
  expect([-1, 0, 59, 60, 1_439, 1_440, 5_000].map(up)).toEqual([
    "< 1 min", "< 1 min", "59 min", "1 h", "23 h", "1 day", "3 days",
  ]);
});

test("ports", () => {
  const port = (host: string | null, container: string, protocol = "tcp") => ({
    host, container, protocol, address: null, by: "a.container", hostNetwork: false, answering: [], clashes: [],
  });
  const dns = [port("53", "53"), port("53", "53", "udp"), port("8080", "80"), port("8080", "80"), port(null, "90")];
  expect(shortPorts(dns)).toBe("53, 53/udp, 8080, random");
  expect(longPorts(dns.slice(1, 3))).toBe("53 → 53/udp\n8080 → 80/tcp");
});
