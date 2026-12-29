<script lang="ts">
  import type { Committed, GitTarget } from "../../api/types.ts";
  import { machineHref } from "../../router.svelte.ts";
  import { commits } from "../../state/commits.svelte.ts";
  import { short } from "../../syncs.ts";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Notice from "../../ui/Notice.svelte";
  import { list, problems, progress } from "./shared.ts";

  let { committed }: { committed: Committed } = $props();
  const { commit, targets } = $derived(committed);
  const wayOf = (target: GitTarget) => commits.of(target, commit);
  const well = $derived(progress(targets, wayOf));
</script>

<!-- How far a commit is that was made here. Put it into something with the role `status`. -->
<div class="flex flex-col gap-2">
  {#if well}
    <p class="rounded-box bg-accent-soft px-4 py-2">Committed {short(commit)}. {well}</p>
  {/if}
  {#each problems(targets, wayOf) as { known, text, names, machines } (`${known} ${text}`)}
    {const title = $derived(known ? `but ${list(names)} ${names.length === 1 ? "has" : "have"} a problem with it` : `but ${list(names)} may not have it yet`)}
    <Notice tone={known ? "bad" : "warn"} title="Committed {short(commit)}, {title}">
      <ErrorText {text} />
      <p class="mt-1 flex flex-wrap gap-x-3">
        <span>The change is in the repository.</span>
        {#each machines as machine (machine)}
          <a href={machineHref(machine, "syncs")} class="font-medium text-accent hover:underline">Git syncs of {machine}</a>
        {/each}
      </p>
    </Notice>
  {/each}
</div>
