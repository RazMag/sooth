<script lang="ts">
  import type { Machine } from "../../api/types.ts";
  import { names, RESOURCES, type Resource, type ResourceKind } from "../../resources.ts";
  import { type ResourceAddress, resourceHref } from "../../router.svelte.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { keepFocus } from "../../ui/focus.ts";
  import Status from "../../ui/Status.svelte";

  interface Props {
    all: Resource[];
    kind: ResourceKind;
    /** What is open. */
    address: ResourceAddress;
    href: (to: ResourceAddress) => string;
    live: (machine: Machine) => boolean;
    /** There is no room for columns. */
    compact: boolean;
  }
  let { all, kind, address, href, live, compact }: Props = $props();

  const columns = $derived(RESOURCES[kind].columns);
  const several = $derived(machines.all.length > 1);
  const HEAD = "py-2 pr-4 text-left text-label font-medium text-muted";
</script>

<div class="overflow-hidden rounded-box border border-line-strong bg-surface">
  <table class="w-full table-fixed">
    <thead class={compact ? "sr-only" : ""}>
      <tr>
        <th class={[HEAD, "pl-4"]}>Name</th>
        {#if !compact}
          {#if several}<th class={[HEAD, "w-32"]}>Machine</th>{/if}
          {#each columns as { label } (label)}<th class={HEAD}>{label}</th>{/each}
          <th class={HEAD}>Used by</th>
        {:else}
          <th class={all.some(({ problem }) => problem) ? "w-28" : "w-4"}>Problem</th>
        {/if}
      </tr>
    </thead>
    <tbody>
      {#each all as resource (resourceHref({ kind, machine: resource.machine.id, name: resource.name }))}
        {const { machine, name, problem, users } = $derived(resource)}
        {const old = $derived(!live(machine))}
        {const current = $derived(address.name === name && address.machine === machine.id)}
        <!-- It can go away right after one has come back to it. -->
        <tr
          {@attach keepFocus}
          class={[
            "relative h-14 border-t border-line mid:h-11.25",
            compact && "first:border-t-0",
            old && "text-muted",
            current ? "bg-accent-soft" : problem && !old ? "bg-warn-soft" : "hover:bg-raised",
          ]}
        >
          <td class="py-1 pr-4 pl-4">
            <!-- Its `after` covers the row, so all of it can be pressed. -->
            <a
              href={href({ kind, machine: machine.id, name })}
              title={resource.label ? undefined : name}
              aria-current={current ? "true" : undefined}
              class="block truncate font-bold outline-none after:absolute after:inset-0 focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-accent"
            >
              {resource.label ?? name}
            </a>
            {#if compact}
              {const first = $derived(
                kind === "ports" ? names(users) : problem && columns[0]!.problem ? "" : (columns[0]!.alone ?? columns[0]!.cell)(resource, clock.now),
              )}
              <div class="truncate text-label text-muted">{[several && machine.id, first].filter(Boolean).join(" · ")}</div>
            {/if}
          </td>
          {#if compact}
            <td class="pr-4 text-right">{#if problem}<Status word={problem} tone="warn" {old} />{/if}</td>
          {:else}
            {#if several}<td class="truncate pr-4" title={machine.id}>{machine.id}</td>{/if}
            {#each columns as column (column.label)}
              {const text = $derived(column.cell(resource, clock.now))}
              <td class="truncate pr-4" title={column.problem && problem ? undefined : text}>
                {#if column.problem && problem}<Status word={problem} tone="warn" {old} />{:else}{text}{/if}
              </td>
            {/each}
            <td class={["truncate pr-4", users.length === 0 && "text-muted"]} title={names(users, 50)}>{names(users) || "Nothing"}</td>
          {/if}
        </tr>
      {/each}
    </tbody>
  </table>
</div>
