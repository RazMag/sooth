<script lang="ts">
  import { actions } from "../../state/actions.svelte.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import { renewing } from "../../state/renewing.svelte.ts";
  import { usage } from "../../state/usage.svelte.ts";
  import { router, unitHref } from "../../router.svelte.ts";
  import { missing } from "../../resources.ts";
  import { nameOf, unitStatus } from "../../status.ts";
  import { STARTS } from "../../templates.ts";
  import Checkbox from "../../ui/Checkbox.svelte";
  import Status from "../../ui/Status.svelte";
  import { bytes, longPorts, percent, shortPorts, uptime } from "../../usage.ts";
  import ActionNotice from "./ActionNotice.svelte";
  import { filters } from "./filters.svelte.ts";
  import type { Listed } from "./groups.ts";
  import RenewNotice from "./RenewNotice.svelte";
  import RowAction from "./RowAction.svelte";
  import { selection } from "./rows.svelte.ts";

  interface Props extends Listed {
    /** What is shown isn't known to be true any more. */
    old: boolean;
    /** Its group is closed: only what went wrong is shown. */
    hidden: boolean;
    /** Its panel is open. */
    current: boolean;
    /** Besides name and status. */
    columns: { some: boolean; all: boolean; count: number };
  }
  let { machine, unit, old, hidden, current, columns }: Props = $props();

  // Every row is a component of its own for as long as its unit is listed.
  // svelte-ignore state_referenced_locally
  const address = { machine: machine.id, file: unit.file };
  const watch = usage.watch(address);

  const status = $derived(unitStatus(unit));
  const now = $derived(!old && unit.state?.sub === "running" ? usage.get(address) : undefined);
  const memory = $derived(now?.memory == null ? "" : bytes(now.memory));
  const name = $derived(nameOf(unit.file));
  /** Of a machine that is away nobody knows it. */
  const lacks = $derived.by(() => {
    if (old) return [];
    const { secrets, variables } = missing(machine, unit);
    return [...secrets.map((name) => `secret ${name}`), ...variables.map((name) => `variable ${name}`)];
  });
  const twice = $derived(
    unit.ports.flatMap((port) => (port.clashes.length > 0 ? `${shortPorts([port])}: also ${port.clashes.map(nameOf).join(", ")}` : [])),
  );
  const NUMBER = "pr-4 text-right whitespace-nowrap tabular-nums";
</script>

{#if !hidden}
  <tr
    {@attach watch}
    class={[
      "relative h-14 border-t border-line mid:h-11.25",
      old && "text-muted",
      current
        ? "bg-accent-soft"
        : !old && status.tone === "bad"
          ? "bg-bad-soft"
          : !old && status.tone === "warn"
            ? "bg-warn-soft"
            : "hover:bg-raised",
    ]}
  >
    <!-- Above the link that covers the row. -->
    <td class="relative z-1 p-0">
      <Checkbox
        label="Select {name}"
        checked={!old && selection.has(address)}
        disabled={old}
        change={(on) => selection.set([address], on)}
      />
    </td>
    <td class="pr-4">
      <!-- One cell, so that a phone can show them as two lines. -->
      <div class="mid:grid mid:grid-cols-[2fr_3fr] mid:gap-4">
        <!-- Its `after` covers the row, so all of it can be pressed. -->
        <a
          href={filters.unit(address, { tab: router.query.get("tab") })}
          data-row={unitHref(address)}
          aria-current={current ? "true" : undefined}
          title={unit.image ? `${unit.file}\n${unit.image}` : unit.file}
          class="block truncate font-bold outline-none after:absolute after:inset-0 focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-accent"
        >
          {name}
        </a>
        <!-- Where names alone don't say what something is. -->
        <div class="truncate text-label text-muted mid:text-body">
          {#if lacks.length > 0}
            <span class="mr-1 font-medium text-warn" title="Missing: {lacks.join(", ")}">{lacks.length} missing</span>
          {/if}
          {#if !old && twice.length > 0}
            <span class="mr-1 font-medium text-warn" title={twice.join("\n")}>port used twice</span>
          {/if}
          {unit.image ?? (filters.show === "containers" ? "" : unit.kind)}
        </div>
      </div>
    </td>
    <td class="pr-4">
      <Status {...status} {old} />
      {#if !columns.some && memory}<div class="pl-4.5 text-label text-muted tabular-nums">{memory}</div>{/if}
    </td>
    {#if columns.all}
      <td class="truncate pr-4 tabular-nums" title={longPorts(unit.ports)}>{shortPorts(unit.ports)}</td>
      <td class={NUMBER}>{now?.cpu == null ? "" : percent(now.cpu)}</td>
    {/if}
    {#if columns.some}<td class={NUMBER}>{memory}</td>{/if}
    {#if columns.all}
      <td class={NUMBER} title={now?.since ? `Since ${new Date(now.since).toLocaleString("en-GB")}` : undefined}>
        {now?.since ? uptime(now.since, clock.now) : ""}
      </td>
    {/if}
    {#if columns.some}
      <!-- A phone has no room for it. The panel has it too. -->
      <td class="p-0">
        {#if !old && STARTS.includes(unit.kind)}<RowAction {address} {unit} />{/if}
      </td>
    {/if}
  </tr>
{/if}
{#if !current && actions.failure(address)}
  <tr>
    <td colspan={columns.count} class="px-4 pt-1 pb-3">
      <ActionNotice {address} logs={{ full: false }} />
    </td>
  </tr>
{/if}
{#if !current && renewing.of(address)?.problem}
  <tr>
    <td colspan={columns.count} class="px-4 pt-1 pb-3"><RenewNotice {address} /></td>
  </tr>
{/if}
