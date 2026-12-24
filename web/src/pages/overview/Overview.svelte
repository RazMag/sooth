<script lang="ts">
  import { machines } from "../../state/machines.svelte.ts";
  import { apps, counts, linkStatus, plural } from "../../status.ts";
  import Status from "../../ui/Status.svelte";
  import MachineNotice from "../MachineNotice.svelte";

  const old = $derived(machines.link === "lost");
  const { running, failed } = $derived(counts(machines.all));
  const known = $derived(machines.all.some((m) => m.facts));
  const headline = $derived(
    failed > 0
      ? `${plural(failed, "container")} failed, ${running} running`
      : `${plural(running, "container")} running`,
  );
</script>

<div class="mx-auto max-w-328">
  <h1 class="text-headline">{known ? headline : "Overview"}</h1>
  <div class="mt-5 flex flex-col gap-4">
    {#each machines.all as machine (machine.id)}
      <MachineNotice {machine} />
    {/each}
  </div>
  <ul class="mt-4 grid gap-4 mid:grid-cols-2 wide:grid-cols-3">
    {#each machines.all as machine (machine.id)}
      {const status = $derived(linkStatus(machine.link))}
      {const all = $derived(apps(machine).length)}
      <li class="rounded-box border border-line-strong bg-surface p-5">
        <div class="flex items-center justify-between gap-3">
          <h2 class="truncate" title={machine.id}>{machine.id}</h2>
          <Status {...status} {old} />
        </div>
        {#if machine.facts}
          <dl class="mt-3 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
            <dt class="text-muted">Containers</dt>
            <dd>
              {machine.link.state === "online"
                ? `${counts([machine]).running} of ${all} running`
                : all}
            </dd>
            <dt class="text-muted">System</dt>
            <dd class="truncate" title={machine.facts.system}>{machine.facts.system}</dd>
            <dt class="text-muted">Podman</dt>
            <dd>{machine.facts.podman ?? "Not installed"}</dd>
          </dl>
        {/if}
      </li>
    {/each}
  </ul>
</div>
