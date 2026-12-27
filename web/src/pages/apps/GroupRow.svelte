<script lang="ts">
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import { isTrouble, plural, statusOf } from "../../status.ts";
  import Checkbox from "../../ui/Checkbox.svelte";
  import Status from "../../ui/Status.svelte";
  import { filters } from "./filters.svelte.ts";
  import FolderMenu from "./FolderMenu.svelte";
  import type { Group } from "./groups.ts";
  import { closed, selection } from "./rows.svelte.ts";

  interface Props {
    group: Group;
    old: boolean;
    /** Undefined if it can't be closed now. */
    open: boolean | undefined;
    /** How many columns there are. */
    span: number;
  }
  let { group, old, open, span }: Props = $props();

  const units = $derived(group.units.map(({ file }) => ({ machine: group.machine.id, file })));
  const chosen = $derived(old ? 0 : units.filter((unit) => selection.has(unit)).length);
  const trouble = $derived(old ? 0 : group.units.filter((unit) => isTrouble(group.machine, unit)).length);
  const pod = $derived(group.pod);
</script>

{#snippet title()}
  <span class="truncate text-folder font-bold">{group.name}</span>
  {#if filters.by !== "machine"}<span class="text-muted">{group.machine.id}</span>{/if}
{/snippet}

<tr class="h-11.25 border-t border-line-strong bg-raised">
  <td class="p-0">
    <Checkbox
      label="Select all in {group.name} on {group.machine.id}"
      checked={chosen > 0 && chosen === units.length}
      some={chosen > 0}
      disabled={old || units.length === 0}
      change={(on) => selection.set(units, on)}
    />
  </td>
  <th colspan={span - 1} scope="rowgroup" class="pr-4 font-normal">
    <div class="flex items-center gap-4">
      {#if open === undefined || units.length === 0}
        <span class="flex min-w-0 items-center gap-2">{@render title()}</span>
      {:else}
        <button
          type="button"
          aria-expanded={open}
          onclick={() => closed.toggle(group.key)}
          class="flex min-h-11 min-w-0 items-center gap-2 text-left"
        >
          {@render title()}
          <ChevronDown size={16} class={["shrink-0 text-muted", !open && "-rotate-90"]} aria-hidden="true" />
        </button>
      {/if}
      {#if units.length === 0}
        <span class="whitespace-nowrap text-muted">Empty</span>
      {:else if open === false}
        <span class="whitespace-nowrap text-muted">{units.length}</span>
        {#if trouble > 0}<Status word={plural(trouble, "problem")} tone="bad" />{/if}
      {/if}
      {#if pod}
        <span class="ml-auto flex items-center gap-4">
          <span class="hidden mid:inline"><Status {...statusOf(pod.state, pod.kind)} {old} /></span>
          <a
            href={filters.unit({ machine: group.machine.id, file: pod.file })}
            aria-label="Open the pod {group.name}"
            class="flex min-h-11 items-center font-medium whitespace-nowrap text-accent hover:underline mid:min-h-0"
          >
            Pod
          </a>
        </span>
      {/if}
      {#if group.folder}
        <span class="ml-auto"><FolderMenu machine={group.machine} folder={group.folder} {old} /></span>
      {/if}
    </div>
  </th>
</tr>
