<script lang="ts">
  import { machineHref } from "../../router.svelte.ts";
  import { commits } from "../../state/commits.svelte.ts";
  import { short } from "../../syncs.ts";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Notice from "../../ui/Notice.svelte";

  let { machine, commit }: { machine: string; commit: string } = $props();
  const way = $derived(commits.of(machine, commit));
</script>

<!-- How far a commit is that was made here. Put it into something with the role `status`. -->
{#snippet syncs()}
  <p class="mt-1">
    The change is in the repository.
    <a href={machineHref(machine, "syncs")} class="font-medium text-accent hover:underline">Git syncs of {machine}</a>
  </p>
{/snippet}

{#if way?.state === "failed"}
  <Notice tone="bad" title="Committed {short(commit)}, but {machine} has a problem with it">
    <ErrorText text={way.failure.reason} />
    {@render syncs()}
  </Notice>
{:else if way?.state === "unknown"}
  <Notice tone="warn" title="Committed {short(commit)}, but {machine} may not have it yet">
    <ErrorText text={way.problem.message} />
    {@render syncs()}
  </Notice>
{:else}
  <p class="rounded-box bg-accent-soft px-4 py-2">
    Committed {short(commit)}. {way?.state === "there" ? `${machine} has it.` : `${machine} is getting it…`}
  </p>
{/if}
