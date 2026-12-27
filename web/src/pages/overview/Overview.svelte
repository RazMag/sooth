<script lang="ts">
  import { machineHref } from "../../router.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { counts, health, linkStatus, plural, running as runs } from "../../status.ts";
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
      <li class="rounded-box border border-line-strong bg-surface p-5 max-mid:pt-2">
        <div class="flex items-center justify-between gap-3">
          <h2 class="truncate" title={machine.id}>
            <a href={machineHref(machine.id)} class="flex min-h-11 items-center hover:underline mid:min-h-0">{machine.id}</a>
          </h2>
          <Status {...status} {old} />
        </div>
        {#if machine.facts}
          <dl class="mt-3 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1">
            <dt class="text-muted">Containers</dt>
            <dd>{runs(machine)}</dd>
            <dt class="text-muted">System</dt>
            <dd class="truncate" title={machine.facts.system}>{machine.facts.system}</dd>
            <dt class="text-muted">Podman</dt>
            <dd>{machine.facts.podman ?? "Not installed"}</dd>
          </dl>
          {#if machine.link.state === "online"}
            {#each health(machine.facts).filter(({ ok }) => !ok) as { name, word } (name)}
              <p class="mt-2"><Status word="{name}: {word.toLowerCase()}" tone="warn" {old} /></p>
            {/each}
          {/if}
        {/if}
      </li>
    {/each}
  </ul>
</div>
