import { expect, test } from "vitest";
import { suggestName } from "./name.ts";

test("a name from the address, or better from the machine itself", () => {
  const cases = [
    ["nas", "", "nas"],
    ["me@nas.lan", "", "nas"],
    ["ssh://me@My-NAS.example.org:2222", "", "my-nas"],
    ["me@192.168.1.5", "", "192-168-1-5"],
    ["me@[fd00::1]", "", "fd00-1"],
    ["me@192.168.1.5", "Media_Server.lan", "media-server"],
    ["", "", ""],
  ] as const;
  for (const [ssh, hostname, name] of cases) expect(suggestName(ssh, hostname), ssh).toBe(name);
});
