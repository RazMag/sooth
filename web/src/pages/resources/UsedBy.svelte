<script lang="ts">
  import type { Unit } from "../../api/types.ts";
  import { unitHref } from "../../router.svelte.ts";
  import { statusOf } from "../../status.ts";
  import Status from "../../ui/Status.svelte";

  /** `none` is what to say if there is nobody. */
  let { machine, users, none, old }: { machine: string; users: Unit[]; none: string; old: boolean } = $props();
</script>

<section>
  <h3 class="text-label font-medium text-muted">Used by</h3>
  {#if users.length === 0}
    <p>{none}</p>
  {:else}
    <ul class="mt-1 overflow-hidden rounded-box border border-line-strong bg-surface">
      {#each users as unit (unit.file)}
        <li class="border-b border-line last:border-0">
          <a
            href={unitHref({ machine, file: unit.file })}
            class="flex min-h-11 items-center justify-between gap-4 px-4 -outline-offset-2 hover:bg-raised mid:min-h-9.5"
          >
            <span class="min-w-0 truncate font-medium" title={unit.file}>{unit.file}</span>
            <Status {...statusOf(unit.state, unit.kind)} {old} />
          </a>
        </li>
      {/each}
    </ul>
  {/if}
</section>
