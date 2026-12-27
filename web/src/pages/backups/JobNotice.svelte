<script lang="ts">
  import type { Machine } from "../../api/types.ts";
  import { doing, downWith, failure, type Job, meaning, taken } from "../../backups.ts";
  import { names } from "../../resources.ts";
  import { jobs } from "../../state/backups.svelte.ts";
  import Button from "../../ui/Button.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";

  /** How a backup or restore goes, or how it went. */
  let { job, machine }: { job: Job; machine: Machine } = $props();

  const done = $derived(job.over && !job.problem);
  /** Whoever had failed or was stopped before isn't started. That is for a person to do. */
  const down = $derived(done && job.what === "restore" ? downWith(machine, job.volume) : []);
</script>

{#if job.problem}
  <div>
    <ProblemNotice title={failure(job)} problem={job.problem} />
    <p class="mt-1 max-w-150 text-label text-muted">{meaning(job)}</p>
    <div class="mt-2"><Button onclick={() => jobs.dismiss(job.id)}>Dismiss</Button></div>
  </div>
{:else}
  <div class="flex flex-wrap items-center justify-between gap-x-6 gap-y-2 rounded-box bg-accent-soft px-4 py-3">
    <p role="status" class="min-w-0 wrap-anywhere">
      {#if !done}
        {job.volume}: {doing(job)}
      {:else if job.what === "backUp"}
        {job.volume} is backed up.
      {:else}
        {job.volume} has what was in it on {taken(job.from!)}.
        {#if down.length > 0}{names(down)} {down.length === 1 ? "isn't" : "aren't"} running: start {down.length === 1 ? "it" : "them"} when you're ready.{/if}
      {/if}
    </p>
    {#if done}<Button onclick={() => jobs.dismiss(job.id)}>Dismiss</Button>{/if}
  </div>
{/if}
