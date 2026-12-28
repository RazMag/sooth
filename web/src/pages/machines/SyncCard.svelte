<script lang="ts">
  import type { GitSync, Machine } from "../../api/types.ts";
  import { unitHref } from "../../router.svelte.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import { commits } from "../../state/commits.svelte.ts";
  import { syncRuns } from "../../state/syncs.svelte.ts";
  import { ago } from "../../status.ts";
  import { schedule, until } from "../../timers.ts";
  import Button from "../../ui/Button.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Facts from "../../ui/Facts.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Status from "../../ui/Status.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import CommitNotice from "../apps/CommitNotice.svelte";
  import PushAccess from "../apps/PushAccess.svelte";
  import LocalEdits from "./LocalEdits.svelte";
  import { commitLine, isSilent, isSyncing, outlook, short, syncStatus, TITLES } from "./syncs.ts";

  interface Props {
    machine: Machine;
    old: boolean;
    sync: GitSync;
    run: () => void;
    reload: () => Promise<void>;
    change: () => void;
    remove: () => void;
  }
  let { machine, old, sync, run, reload, change, remove }: Props = $props();

  /** Shows how sooth itself gets to the repository. */
  let access = $state(false);

  let commit = $state<string>();
  async function committed(made: string) {
    commit = made;
    await commits.follow(machine.id, made);
    await reload();
  }

  const unit = $derived(machine.units.find(({ file }) => file === sync.file));
  const asked = $derived(syncRuns.of(machine.id, sync.file));
  const busy = $derived(asked === "busy" || isSyncing(unit));
  const status = $derived(syncStatus(sync, unit));
  const logs = $derived(unitHref({ machine: machine.id, file: sync.file }) + "?tab=logs");

  const next = $derived.by(() => {
    const { timer } = sync;
    if (!timer) return "Only when asked";
    if (timer.active !== "active") return "Not while its timer is off";
    if (busy) return "Known when it's done";
    const then = timer.next ? until(timer.next, clock.now) : "nothing planned";
    return then.charAt(0).toUpperCase() + then.slice(1);
  });
  const facts = $derived([
    { label: "Repository", value: sync.remote },
    { label: "Branch", value: sync.branch },
    { label: "Folder in the repository", value: sync.path || "All of it" },
    ...(sync.secret ? [{ label: "Secret", value: sync.secret }] : []),
    { label: "Commit", value: sync.commit ? `${commitLine(sync.commit)} (${ago(sync.commit.time, clock.now)})` : "None yet" },
    { label: "Last checked", value: sync.asked ? ago(sync.asked, clock.now) : "Not yet" },
    { label: "Next sync", value: next },
    ...(sync.timer ? [{ label: "Schedule", value: schedule(sync.timer.waitsFor) || "None" }] : []),
  ]);
</script>

<section class="rounded-box border border-line-strong bg-surface p-5" aria-label="The folder {sync.folder}">
  <div class="flex flex-wrap items-center justify-between gap-x-6 gap-y-1">
    <h3 class="text-heading font-bold wrap-anywhere">{sync.folder}</h3>
    <div role="status"><Status {...status} {old} /></div>
  </div>
  <div class="mt-3"><Facts {facts} /></div>
  <div role="status" class="mt-4 empty:hidden">
    <!-- A failure is shown below, like any other. -->
    {#if commit && commits.of(machine.id, commit)?.state !== "failed"}<CommitNotice machine={machine.id} {commit} />{/if}
  </div>
  {#if !busy && !(commit && commits.of(machine.id, commit)?.state === "busy")}
    {#each sync.failures as failure (failure.step)}
      <div class="mt-4">
        <Notice tone="bad" title="{TITLES[failure.step]}{failure.commit ? `: ${short(failure.commit)}` : ''}">
          <ErrorText text={failure.reason} />
          <p class="mt-1">
            {failure.edited.length > 0 ? "Commit what was changed on the machine, or discard it. Until then nothing new comes from git." : outlook(failure, sync)}
          </p>
          <p class="mt-1 text-label text-muted">Since {ago(failure.since, clock.now)}</p>
        </Notice>
      </div>
      {#if failure.edited.length > 0}
        <div class="mt-4"><LocalEdits machine={machine.id} {sync} {old} {reload} {committed} /></div>
      {/if}
    {/each}
    {#if asked instanceof Error}
      <div class="mt-4"><ProblemNotice title="Can't sync {sync.folder}" problem={asked} /></div>
    {/if}
    {#if asked instanceof Error || isSilent(sync, unit)}
      <p class="mt-3">
        {#if !(asked instanceof Error)}The last sync couldn't begin.{/if}
        <a href={logs} class="font-medium text-accent hover:underline">See why in the logs</a>
      </p>
    {/if}
  {/if}
  {#if access}
    <section class="mt-4 border-t border-line pt-4">
      <h4 class="mb-2 font-bold">How sooth pushes changes</h4>
      <PushAccess machine={machine.id} sync={sync.file} />
    </section>
  {/if}
  <div class="mt-4 flex flex-wrap gap-2 border-t border-line pt-4">
    <Button disabled={old} {busy} onclick={() => {
        commit = undefined;
        run();
      }}>{busy ? "Syncing…" : "Sync now"}</Button>
    <Button disabled={old} onclick={change}>Change</Button>
    <Button aria-expanded={access} onclick={() => (access = !access)}>Sooth's login</Button>
    <Button disabled={old || busy} onclick={remove}>Remove</Button>
    {#if unit}
      <a href={unitHref({ machine: machine.id, file: sync.file })} class="flex min-h-11 items-center px-2 font-medium text-accent hover:underline mid:min-h-0">
        {sync.file}
      </a>
    {/if}
  </div>
</section>
