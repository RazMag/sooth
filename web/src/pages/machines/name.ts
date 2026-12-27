// What to call a new machine. No Svelte here.

/** The host in what `ssh` takes: `ssh://me@nas.lan:22` is `nas.lan`. */
function hostOf(ssh: string): string {
  const host = ssh.replace(/^ssh:\/\//, "").split("/")[0]!.replace(/^.*@/, "");
  return /^\[(.*)\]/.exec(host)?.[1] ?? host.replace(/:\d+$/, "");
}

/** A name the server takes: see `MachineId` in crates/server/src/config.rs. */
export function suggestName(ssh: string, hostname = ""): string {
  const host = hostname || hostOf(ssh);
  // The numbers of an address all belong to it.
  const first = /^[\d.]+$|:/.test(host) ? host : host.split(".")[0]!;
  return first
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-|-$/g, "")
    .slice(0, 40);
}
