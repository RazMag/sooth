<script lang="ts">
  import { Problem } from "../../api/client.ts";
  import { machineHref } from "../../router.svelte.ts";

  let { machine, problem }: { machine: string; problem: Error | undefined } = $props();
</script>

<!-- What to do if the repository has another version of a file than the machine, and it isn't being edited. -->
{#if problem instanceof Problem && problem.code === "conflict"}
  <p>
    {machine} doesn't have the newest version yet. Press Sync now under
    <a href={machineHref(machine, "syncs")} class="font-medium text-accent hover:underline">Git syncs</a>, look at the file again and
    then try again.
  </p>
{/if}
