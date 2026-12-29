<script lang="ts">
  import { KINDS, resources, sentence } from "../../resources.ts";
  import { machineHref, resourceHref } from "../../router.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { apps, counts, health, linkStatus, plural, running as runs } from "../../status.ts";
  import { usage } from "../../state/usage.svelte.ts";
  import { syncUnits } from "../../syncs.ts";
  import Notice from "../../ui/Notice.svelte";
  import Status from "../../ui/Status.svelte";
  import Failure from "./Failure.svelte";
  import MachineApps from "./MachineApps.svelte";
  import MachineNotice from "../MachineNotice.svelte";

  const old = $derived(machines.link === "lost");
  const { running, failed } = $derived(counts(machines.all));
  const online = $derived(old ? [] : machines.all.filter(({ link }) => link.state === "online"));
  /** What will fail later, if nobody looks at it. */
  const later = $derived(KINDS.flatMap((kind) => resources(kind, online)).filter(({ problem }) => problem));
  /** Not with the first load: many have none. */
  const some = $derived(online.some((m) => syncUnits(m).length > 0));
  const git = $derived(some && import("./Unsynced.svelte"));
  /** Nor is this: most have nothing from sooth 1. */
  const any = $derived(online.length > 0);
  const v1 = $derived(any && import("./FromV1.svelte"));
  const known = $derived(machines.all.some((m) => m.facts));
  const failures = $derived(
    old ? [] : machines.all.flatMap((machine) => (machine.link.state === "online" ? apps(machine) : []).flatMap((unit) => (unit.state?.active === "failed" ? [{ machine, unit }] : []))),
  );
  /** If many have failed at once it's mostly for one reason. */
  const MOST = 5;
  /** Not with the first load either: none of it is known at once. */
  const more = $derived(known && import("./More.svelte"));
  const headline = $derived(
    failed > 0
      ? `${plural(failed, "container")} failed, ${running} running`
      : `${plural(running, "container")} running`,
  );
  /** The bars of all machines are on one scale. */
  const most = $derived(
    Math.max(...machines.all.flatMap((machine) => apps(machine).map(({ file }) => usage.get({ machine: machine.id, file })?.memory ?? 0)), 1),
  );
</script>

<div class="mx-auto max-w-328">
  <h1 class="text-headline">{known ? headline : "Overview"}</h1>
  <div class="mt-5 flex flex-col gap-4">
    {#each failures.slice(0, MOST) as { machine, unit } (`${machine.id}/${unit.file}`)}
      <Failure {machine} {unit} />
    {/each}
    {#if failures.length > MOST}
      <a href="/apps?trouble=1" class="flex min-h-11 items-center self-start font-medium text-accent hover:underline mid:min-h-0">
        {plural(failures.length - MOST, "more container")} failed
      </a>
    {/if}
    {#each machines.all as machine (machine.id)}
      <MachineNotice {machine} />
    {/each}
    {#if git}
      {#await git then { default: Unsynced }}<Unsynced />{:catch}<!-- Machines has it too. -->{/await}
    {/if}
    {#if v1}
      {#await v1 then { default: FromV1 }}<FromV1 {online} />{:catch}<!-- `More` says so. -->{/await}
    {/if}
    {#if later.length > 0}
      <Notice tone="warn" title={plural(later.length, "configuration warning")}>
        <ul class="mt-1">
          {#each later as one (`${one.kind} ${one.machine.id}/${one.name}`)}
            <li>
              <a
                href={resourceHref({ kind: one.kind, machine: one.machine.id, name: one.name })}
                class="flex min-h-11 items-center wrap-anywhere hover:underline mid:min-h-7"
              >
                {sentence(one)}
              </a>
            </li>
          {/each}
        </ul>
      </Notice>
    {/if}
  </div>
  <ul class="mt-4 grid grid-cols-1 items-start gap-4 mid:grid-cols-2 wide:grid-cols-3">
    {#each machines.all as machine (machine.id)}
      {const status = $derived(linkStatus(machine.link))}
      <li class="min-w-0 rounded-box border border-line-strong bg-surface p-5 max-mid:pt-2">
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
          <MachineApps {machine} {most} old={old || machine.link.state !== "online"} />
        {/if}
      </li>
    {/each}
  </ul>
  {#if more}
    {#await more then { default: More }}<More />{:catch}<p class="mt-6">Can't load the rest of this page. Sooth may have been updated: load it anew.</p>{/await}
  {/if}
</div>
