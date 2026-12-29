<script lang="ts">
  import type { Machine } from "../../api/types.ts";
  import { unitHref } from "../../router.svelte.ts";
  import { usage } from "../../state/usage.svelte.ts";
  import { apps, isTrouble, nameOf, plural, statusOf } from "../../status.ts";
  import { bytes } from "../../usage.ts";
  import Status from "../../ui/Status.svelte";

  interface Props {
    machine: Machine;
    /** What the longest bar stands for, in bytes. */
    most: number;
    /** What is shown isn't known to be true any more. */
    old: boolean;
  }
  let { machine, most, old }: Props = $props();

  /** Apps has all of them. */
  const MOST = 12;
  // By name, or they would change places all the time.
  const all = $derived(
    apps(machine).toSorted((a, b) => Number(isTrouble(machine, b)) - Number(isTrouble(machine, a)) || nameOf(a.file).localeCompare(nameOf(b.file), "en", { numeric: true })),
  );
</script>

{#if all.length > 0}
  <ul class="mt-4 border-t border-line pt-2">
    {#each all.slice(0, MOST) as unit (unit.file)}
      {const address = $derived({ machine: machine.id, file: unit.file })}
      {const running = $derived(!old && unit.state?.sub === "running")}
      {const memory = $derived(running ? usage.get(address)?.memory : undefined)}
      {#key unitHref(address)}
        <li {@attach usage.watch(address)} class={["flex min-h-11 items-center gap-3 mid:min-h-8", old && "text-muted"]}>
          <a href={unitHref(address)} class="min-w-0 flex-1 truncate hover:underline" title={nameOf(unit.file)}>{nameOf(unit.file)}</a>
          {#if running}
            <!-- The number says it all. -->
            <span class="h-2 w-20 shrink-0 overflow-hidden rounded-full bg-raised" aria-hidden="true">
              <span class="block h-full rounded-full bg-accent" style:width="{((memory ?? 0) / most) * 100}%"></span>
            </span>
            <span class="w-16 shrink-0 text-right text-label whitespace-nowrap tabular-nums">{memory == null ? "–" : bytes(memory)}</span>
          {:else}
            <span class="text-label"><Status {...statusOf(unit.state)} {old} /></span>
          {/if}
        </li>
      {/key}
    {/each}
  </ul>
  {#if all.length > MOST}
    <a href="/apps?{new URLSearchParams({ machine: machine.id })}" class="flex min-h-11 items-center font-medium text-accent hover:underline mid:min-h-8">
      {plural(all.length - MOST, "more container")}
    </a>
  {/if}
{/if}
