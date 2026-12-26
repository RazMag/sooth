<script lang="ts">
  import { NEW, router, unitHref } from "../../router.svelte.ts";
  import { actions } from "../../state/actions.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { nameOf, plural, statusOf } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Status from "../../ui/Status.svelte";
  import MachineNotice from "../MachineNotice.svelte";
  import ActionNotice from "./ActionNotice.svelte";
  import { folders } from "./folders.ts";
  import NewUnit from "./NewUnit.svelte";
  import RowAction from "./RowAction.svelte";
  import UnitPanel from "./UnitPanel.svelte";

  const all = $derived(folders(machines.all));
  const total = $derived(all.reduce((sum, folder) => sum + folder.units.length, 0));
  const waiting = $derived(
    machines.link === "connecting" || machines.all.some((m) => m.link.state === "connecting"),
  );
  /** Name and image are one cell, so that a phone can show them as two lines. */
  const COLUMNS = "mid:grid mid:grid-cols-[2fr_3fr] mid:gap-4";

  const open = $derived(router.unit);
  const full = $derived(open !== null && router.query.get("full") === "1");
  const tab = $derived(router.query.get("tab"));

  /** Something is beside the list, or over it. */
  const beside = $derived(open !== null || router.creating);

  let list: HTMLElement;
  let panel = $state<HTMLElement>();
  const rows = () => [...list.querySelectorAll<HTMLAnchorElement>("a[data-row]")];

  // Where the keyboard goes on: at the panel if it hides the list, and back at
  // the row once it's closed.
  let last: string | undefined;
  $effect(() => {
    if (beside) {
      last = open ? unitHref(open) : NEW;
      const covers = list.offsetParent === null;
      if (covers || !open) panel?.querySelector<HTMLElement>("[data-title]")?.focus();
    } else if (last) {
      const back = last === NEW ? list.querySelector<HTMLElement>("[data-new]") : undefined;
      (back ?? rows().find((row) => row.dataset.row === last))?.focus();
      last = undefined;
    }
  });

  function key(event: KeyboardEvent) {
    if (event.defaultPrevented || event.ctrlKey || event.metaKey || event.altKey) return;
    if (event.key === "Escape" && beside) {
      router.go("/apps");
      return;
    }
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    const all = step ? rows() : [];
    const at = all.findIndex((row) => row === document.activeElement);
    if (!step || at < 0) return;
    event.preventDefault();
    const next = all[at + step];
    next?.focus();
    // An open panel follows.
    if (next && open) router.go(next.href, { replace: true });
  }
</script>

<svelte:window onkeydown={key} />

<div class="mid:flex mid:h-full">
  <div
    bind:this={list}
    class={[
      "min-w-0 flex-1 px-4 pt-6 pb-24 mid:overflow-y-auto mid:px-6 mid:pb-6",
      full ? "hidden" : beside && "hidden wide:block",
    ]}
  >

  <div class="flex items-center justify-between gap-4">
    <h1>Apps</h1>
    {#if machines.all.some((m) => m.link.state === "online")}
      <Button look={beside ? "normal" : "main"} onclick={() => router.go(NEW)} data-new>New quadlet</Button>
    {/if}
  </div>
  <p class="text-muted">
    {#if total > 0}
      {plural(total, "container")}
    {:else if waiting}
      Connecting…
    {/if}
  </p>

  <div class="mt-4 flex flex-col gap-4">
    {#each machines.all as machine (machine.id)}
      <MachineNotice {machine} />
    {/each}

    {#if total > 0}
      <div class="overflow-hidden rounded-box border border-line-strong bg-surface">
        <table class="w-full table-fixed border-collapse text-left">
          <!-- Here, because a phone shows no header that could say it. -->
          <colgroup><col /><col class="w-36 mid:w-44" /></colgroup>
          <thead class="hidden bg-raised text-label text-muted mid:table-header-group">
            <tr class="h-10">
              <th class="px-4 font-medium" scope="col">
                <div class={COLUMNS}><span>Name</span> <span>Image</span></div>
              </th>
              <th class="px-4 font-medium" scope="col">Status</th>
            </tr>
          </thead>
          {#each all as folder (folder.key)}
            {const old = $derived(machines.link === "lost" || folder.machine.link.state !== "online")}
            <tbody>
              <tr class="h-11.25 border-t border-line-strong bg-raised">
                <th colspan="2" scope="rowgroup" class="truncate px-4 font-normal">
                  <span class="text-folder font-bold">{folder.name || "No folder"}</span>
                  <span class="ml-2 text-muted">{folder.machine.id}</span>
                </th>
              </tr>
              {#each folder.units as unit (unit.file)}
                {const status = $derived(statusOf(unit.state))}
                {const address = $derived({ machine: folder.machine.id, file: unit.file })}
                {const selected = $derived(open?.machine === address.machine && open.file === unit.file)}
                <tr
                  class={[
                    "relative h-14 border-t border-line mid:h-11.25",
                    old && "text-muted",
                    selected
                      ? "bg-accent-soft"
                      : !old && status.tone === "bad"
                        ? "bg-bad-soft"
                        : !old && status.tone === "warn"
                          ? "bg-warn-soft"
                          : "hover:bg-raised",
                  ]}
                >
                  <td class="px-4">
                    <div class={COLUMNS}>
                      <!-- Its `after` covers the row, so all of it can be pressed. -->
                      <a
                        href={unitHref(address, { tab })}
                        data-row={unitHref(address)}
                        aria-current={selected ? "true" : undefined}
                        title={unit.image ? `${unit.file}\n${unit.image}` : unit.file}
                        class="truncate font-bold outline-none after:absolute after:inset-0 focus-visible:after:outline-2 focus-visible:after:-outline-offset-2 focus-visible:after:outline-accent"
                      >
                        {nameOf(unit.file)}
                      </a>
                      <div class="truncate text-label text-muted mid:text-body">
                        {unit.image ?? ""}
                      </div>
                    </div>
                  </td>
                  <td class="pl-4 pr-4 mid:pr-2">
                    <div class="flex items-center justify-between">
                      <Status {...status} {old} />
                      {#if !old}
                        <!-- A phone has no room for it. The panel has it too. -->
                        <div class="hidden mid:block"><RowAction {address} {unit} /></div>
                      {/if}
                    </div>
                  </td>
                </tr>
                {#if !selected && actions.failure(address)}
                  <tr><td colspan="2" class="px-4 pb-3 pt-1"><ActionNotice {address} logs={{ full: false }} /></td></tr>
                {/if}
              {/each}
            </tbody>
          {/each}
        </table>
      </div>
    {:else if !waiting && machines.link === "open" && machines.all.some((m) => m.facts)}
      <p>There are no containers yet. Create one here, or add a quadlet to a machine.</p>
    {/if}
  </div>
  </div>
  {#if open}
    <section
      bind:this={panel}
      aria-label={nameOf(open.file)}
      class={["flex min-w-0 flex-col mid:flex-1", !full && "wide:max-w-[46%] wide:border-l wide:border-line-strong"]}
    >
      <UnitPanel address={open} {full} />
    </section>
  {:else if router.creating}
    <section
      bind:this={panel}
      aria-label="New quadlet"
      class="flex min-w-0 flex-col mid:flex-1 wide:max-w-[46%] wide:border-l wide:border-line-strong"
    >
      <NewUnit />
    </section>
  {/if}
</div>
