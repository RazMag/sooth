<script lang="ts">
  import type { Machine } from "../../api/types.ts";
  import { NEW, router, unitHref } from "../../router.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { screen } from "../../state/screen.svelte.ts";
  import { nameOf, plural } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Checkbox from "../../ui/Checkbox.svelte";
  import MachineNotice from "../MachineNotice.svelte";
  import { filters } from "./filters.svelte.ts";
  import GroupRow from "./GroupRow.svelte";
  import { list, type Listed, SHOW } from "./groups.ts";
  import { closed, selection } from "./rows.svelte.ts";
  import SelectionBar from "./SelectionBar.svelte";
  import Toolbar from "./Toolbar.svelte";
  import UnitRow from "./UnitRow.svelte";

  const { groups, total, trouble } = $derived(list(machines.all, filters));
  const shown = $derived(groups.flatMap(({ machine, units }) => units.map((unit) => ({ machine, unit }))));
  const count = $derived(plural(total, SHOW[filters.show].one));
  // Making a thousand rows takes a while. So the first ones come at once, which is
  // more than fit on a screen, and the rest with the next frames: nobody has to
  // wait for them while typing.
  const STEP = 100;
  let limit = $state(STEP);
  $effect.pre(() => {
    void [filters.q, filters.machine, filters.show, filters.trouble, filters.by];
    limit = STEP;
  });
  $effect(() => {
    if (limit >= shown.length) return;
    const next = setTimeout(() => (limit += STEP));
    return () => clearTimeout(next);
  });
  const drawn = $derived.by(() => {
    let room = limit;
    const some = [];
    for (const group of groups) {
      if (room <= 0) break;
      some.push({ group, units: group.units.slice(0, room) });
      room -= group.units.length;
    }
    return some;
  });

  /** Nothing that was found should be in a closed group. */
  const searching = $derived(filters.q.trim() !== "" || filters.trouble);

  const live = ({ machine }: { machine: Machine }) =>
    machines.link !== "lost" && machine.link.state === "online";
  const addressOf = ({ machine, unit }: Listed) => ({ machine: machine.id, file: unit.file });
  const chosen = $derived(shown.filter((one) => live(one) && selection.has(addressOf(one))));
  const waiting = $derived(
    machines.link === "connecting" || machines.all.some((m) => m.link.state === "connecting"),
  );
  const open = $derived(router.unit);
  const full = $derived(open !== null && router.query.get("full") === "1");

  /** Something is beside the list, or over it. */
  const beside = $derived(open !== null || router.creating);

  const columns = $derived.by(() => {
    const [some, all] = [screen.mid, screen.wide && !beside];
    return { some, all, count: 3 + (some ? 2 : 0) + (all ? 3 : 0) };
  });

  /** Not with the first load, which would be too big. Loaded right after it, so that nobody waits. */
  let panels = $state.raw<typeof import("./panels.ts")>();
  let broken = $state(false);
  import("./panels.ts").then(
    (loaded) => (panels = loaded),
    () => (broken = true),
  );

  let page: HTMLElement;
  let panel = $state<HTMLElement>();
  const rows = () => [...page.querySelectorAll<HTMLAnchorElement>("a[data-row]")];

  // Where the keyboard goes on: at the panel if it hides the list, and back at
  // the row once it's closed.
  let last: string | undefined;
  $effect(() => {
    if (beside) {
      last = open ? unitHref(open) : NEW;
      if (!panels) return;
      const covers = page.offsetParent === null;
      if (covers || !open) panel?.querySelector<HTMLElement>("[data-title]")?.focus();
    } else if (last) {
      const back = last === NEW ? page.querySelector<HTMLElement>("[data-new]") : undefined;
      (back ?? rows().find((row) => row.dataset.row === last))?.focus();
      last = undefined;
    }
  });

  // One can come here without having pressed its row.
  $effect(() => {
    if (!open) return;
    const row = rows().find((row) => row.dataset.row === unitHref(open));
    row?.closest("tr")?.scrollIntoView({ block: "nearest" });
  });

  function key(event: KeyboardEvent) {
    if (event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.key === "Escape" && beside) {
      router.go(filters.list);
      return;
    }
    // The rest of the list would be in between.
    if (event.key === "Enter" && open && (event.target as Element).matches("a[data-row][aria-current]")) {
      event.preventDefault();
      panel?.querySelector<HTMLElement>("[data-title]")?.focus();
      return;
    }
    const typing = (event.composedPath()[0] as Element).matches?.("input, select, textarea, [contenteditable]");
    if (event.key === "/" && !typing && page.offsetParent !== null) {
      event.preventDefault();
      page.querySelector<HTMLElement>("[data-filter]")?.focus();
      return;
    }
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    // Without its list there is nothing to move through.
    const all = step && page.offsetParent !== null ? rows() : [];
    const { activeElement: here } = document;
    let at = all.findIndex((row) => row === here);
    if (!step || all.length === 0) return;
    if (at < 0) {
      // Down from the filter leads into the list, and from the panel's title on in it.
      const title = here === document.body || here?.matches("[data-title]");
      if (open && title) {
        at = all.findIndex((row) => row.dataset.row === unitHref(open));
        if (at < 0) return;
      } else if (step < 0 || !here?.matches("[data-filter]")) return;
    } else if (at + step < 0) {
      event.preventDefault();
      page.querySelector<HTMLElement>("[data-filter]")?.focus();
      return;
    }
    event.preventDefault();
    const next = all[at + step];
    next?.focus();
    // An open panel follows.
    if (next && open) router.go(next.href, { replace: true });
  }
</script>

<svelte:window onkeydown={key} />

{#snippet unloaded()}
  {#if broken}<p class="p-5">Can't load this. Sooth may have been updated: load the page anew.</p>{/if}
{/snippet}

{#snippet none()}
  {#if filters.show !== "containers"}
    <Toolbar {trouble} />
    <p>There are no {SHOW[filters.show].one}s yet.</p>
  {:else if machines.link === "open" && machines.all.some((m) => m.facts)}
    <p>There are no containers yet. Create one here, or add a quadlet to a machine.</p>
  {/if}
{/snippet}

<div class="mid:flex mid:h-full">
  <div
    bind:this={page}
    class={[
      "min-w-0 flex-1 px-4 pt-6 pb-24 mid:overflow-y-auto mid:px-6 mid:pb-6",
      full ? "hidden" : beside && "hidden wide:block",
    ]}
  >

  <div class="flex items-center justify-between gap-4">
    <h1>Apps</h1>
    {#if machines.all.some((m) => m.link.state === "online")}
      <Button look={beside ? "normal" : "main"} onclick={() => router.go(filters.create)} data-new>New quadlet</Button>
    {/if}
  </div>
  <p class="text-muted">
    {#if total > 0}
      {shown.length < total ? `${shown.length} of ${count}` : count}
    {:else if waiting}
      Connecting…
    {/if}
  </p>

  <div class="mt-4 flex flex-col gap-4">
    {#each machines.all as machine (machine.id)}
      <MachineNotice {machine} />
    {/each}

    {#if total > 0}
      <Toolbar {trouble} />
    {/if}
    {#if groups.length > 0}
      {#if total === 0 && !waiting}{@render none()}{/if}
      <div class="overflow-hidden rounded-box border border-line-strong bg-surface">
        <table class="w-full table-fixed border-collapse text-left">
          <!-- Here, because a phone shows no header that could say it. -->
          <colgroup>
            <col class="w-11" /><col /><col class="w-32 mid:w-36" />
            {#if columns.all}<col class="w-32" /><col class="w-20" />{/if}
            {#if columns.some}<col class="w-24" />{/if}
            {#if columns.all}<col class="w-24" />{/if}
            {#if columns.some}<col class="w-12" />{/if}
          </colgroup>
          {#if columns.some}
            <thead class="bg-raised text-label text-muted">
              <tr class="h-10">
                <td class="p-0">
                  <Checkbox
                    label="Select all"
                    checked={chosen.length > 0 && chosen.length === shown.filter(live).length}
                    some={chosen.length > 0}
                    disabled={!shown.some(live)}
                    change={(on) => selection.set(shown.filter(live).map(addressOf), on)}
                  />
                </td>
                <th class="pr-4 font-medium" scope="col">
                  <div class="grid grid-cols-[2fr_3fr] gap-4"><span>Name</span> <span>Image</span></div>
                </th>
                <th class="pr-4 font-medium" scope="col">Status</th>
                {#if columns.all}
                  <th class="pr-4 font-medium" scope="col">Ports</th>
                  <th class="pr-4 text-right font-medium" scope="col" title="100 % is one core">CPU</th>
                {/if}
                <th class="pr-4 text-right font-medium" scope="col" title="As systemd counts it: with cached files">
                  Memory
                </th>
                {#if columns.all}<th class="pr-4 text-right font-medium" scope="col">Uptime</th>{/if}
                <td></td>
              </tr>
            </thead>
          {/if}
          {#each drawn as { group, units } (group.key)}
            {const old = $derived(!live(group))}
            {const isOpen = $derived(searching || !closed.has(group.key))}
            <tbody>
              <GroupRow {group} {old} open={searching ? undefined : isOpen} span={columns.count} />
              {#each units as unit (unit.file)}
                <UnitRow
                  machine={group.machine}
                  {unit}
                  {old}
                  {columns}
                  hidden={!isOpen}
                  current={open?.machine === group.machine.id && open.file === unit.file}
                />
              {/each}
            </tbody>
          {/each}
        </table>
      </div>
    {:else if total > 0}
      <div class="flex flex-col items-start gap-3">
        <p>Nothing matches.</p>
        <Button onclick={() => filters.clear()}>Clear the filter</Button>
      </div>
    {:else if !waiting}
      {@render none()}
    {/if}
    <SelectionBar {chosen} />
  </div>
  </div>
  {#if open}
    <section
      bind:this={panel}
      aria-label={nameOf(open.file)}
      class={["flex min-w-0 flex-col mid:flex-1", !full && "wide:max-w-[46%] wide:border-l wide:border-line-strong"]}
    >
      {#if panels}<panels.UnitPanel address={open} {full} />{:else}{@render unloaded()}{/if}
    </section>
  {:else if router.creating}
    <section
      bind:this={panel}
      aria-label="New quadlet"
      class="flex min-w-0 flex-col mid:flex-1 wide:max-w-[46%] wide:border-l wide:border-line-strong"
    >
      {#if panels}<panels.NewUnit />{:else}{@render unloaded()}{/if}
    </section>
  {/if}
</div>
