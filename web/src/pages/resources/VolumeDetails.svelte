<script lang="ts">
  import { volumeSize } from "../../api/client.ts";
  import type { Resource } from "../../resources.ts";
  import { machineHref, unitHref } from "../../router.svelte.ts";
  import { jobs, type Known } from "../../state/backups.svelte.ts";
  import Button from "../../ui/Button.svelte";
  import Facts from "../../ui/Facts.svelte";
  import { bytes } from "../../usage.ts";
  import ConfirmDialog from "../apps/ConfirmDialog.svelte";
  import LoadProblem from "../apps/LoadProblem.svelte";
  import BackupList from "../backups/BackupList.svelte";
  import JobNotice from "../backups/JobNotice.svelte";
  import Stops from "../backups/Stops.svelte";
  import UsedBy from "./UsedBy.svelte";

  interface Props {
    resource: Resource;
    /** What is in its machine's folder. */
    known: Known | undefined;
    old: boolean;
    reload: () => void;
  }
  let { resource, known, old, reload }: Props = $props();
  const { machine, name, volume, quadlet, users } = $derived(resource);

  const job = $derived(jobs.of(machine.id, name));
  const busy = $derived(!!known?.found?.running || jobs.all.some((one) => one.machine === machine.id && !one.over));
  const files = $derived(known?.found?.files.filter((one) => one.volume === name) ?? []);

  // Reads all of the volume, so only for the one that is open. A restore makes it another one.
  let size = $state.raw<number | null | Error>();
  const settled = $derived(!job || job.over);
  $effect(() => {
    if (old || !volume || !settled) return;
    let current = true;
    volumeSize(machine.id, name).then(
      (now) => current && (size = now),
      (problem: Error) => current && (size = problem),
    );
    return () => (current = false);
  });

  const facts = $derived([
    { label: "Machine", value: machine.id },
    ...(volume ? [{ label: "Driver", value: volume.driver }] : []),
    ...(volume && !old ? [{ label: "Size", value: size === undefined ? "Measuring…" : typeof size === "number" ? bytes(size) : "Can't tell" }] : []),
  ]);

  let asking = $state(false);
  async function start() {
    jobs.start(machine.id, name);
  }
</script>

{#if job}<JobNotice {job} {machine} />{/if}
<Facts {facts} />
{#if quadlet}
  <p>
    Made by <a href={unitHref({ machine: machine.id, file: quadlet.file })} class="font-medium text-accent wrap-anywhere hover:underline">{quadlet.file}</a>
  </p>
{/if}

{#if volume}
  <div><Button look="main" disabled={old || busy} onclick={() => (asking = true)}>Back up</Button></div>
{:else if machine.supplies?.problem}
  <p class="text-muted">Podman can't say whether it's there.</p>
{:else}
  <p>It isn't there yet. Podman makes it when what uses it starts for the first time.</p>
{/if}

<section>
  <h3 class="text-label font-medium text-muted">Backups</h3>
  {#if old && !known?.found}
    <p class="text-muted">Sooth can't reach {machine.id}, so it can't show them.</p>
  {:else if known?.failed && !old}
    <div class="mt-1"><LoadProblem title="Can't show the backups" problem={known.failed} again={reload} /></div>
  {:else if known?.found?.problem}
    <div class="mt-1"><LoadProblem title="Can't read the backup folder" problem={new Error(known.found.problem)} again={reload} /></div>
  {:else if !known?.found}
    <p class="text-muted">Loading…</p>
  {:else if files.length === 0}
    <p>There are none so far.</p>
  {:else}
    <div class="mt-1"><BackupList {machine} {files} {old} {busy} changed={reload} /></div>
  {/if}
  {#if known?.found}
    {#if known.found.running && !jobs.all.some((one) => one.machine === machine.id && !one.over)}
      <p class="mt-2" role="status">A backup or restore is running on {machine.id}. What it has stopped starts again afterwards.</p>
    {/if}
    <p class="mt-2 max-w-150 text-label text-muted">
      Sooth keeps them on {machine.id}, in <span class="wrap-anywhere">{known.found.folder}</span>.
      <a href={machineHref(machine.id, "backups")} class="font-medium text-accent hover:underline">Change the folder</a>
    </p>
  {/if}
  <p class="mt-1 max-w-150 text-label text-muted">
    They are for going back after an update. If they are on the same disk as the volume, they don't replace regular backups.
  </p>
</section>
<UsedBy machine={machine.id} {users} none="No quadlet uses it." {old} />

{#if asking}
  <ConfirmDialog title={name} act={start} close={() => (asking = false)} look="main" words={{ title: "Back up", button: "Back up", doing: "Starting…" }}>
    <Stops {machine} volume={name} />
    {#if known?.found}<p class="text-label text-muted">The copy goes to <span class="wrap-anywhere">{known.found.folder}</span> on {machine.id}.</p>{/if}
  </ConfirmDialog>
{/if}
