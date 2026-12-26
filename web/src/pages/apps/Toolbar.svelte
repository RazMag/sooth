<script lang="ts">
  import Search from "@lucide/svelte/icons/search";
  import { machines } from "../../state/machines.svelte.ts";
  import Select from "../../ui/Select.svelte";
  import { filters } from "./filters.svelte.ts";
  import { type By, type Show, SHOW } from "./groups.ts";

  let { trouble }: { trouble: number } = $props();

  const places = $derived([
    { value: "", label: "All machines" },
    ...machines.all.map(({ id }) => ({ value: id, label: id })),
  ]);
  const kinds = Object.entries(SHOW).map(([value, { label }]) => ({ value: value as Show, label }));
  const BY: { value: By; label: string }[] = [
    { value: "folder", label: "By folder" },
    { value: "pod", label: "By pod" },
    { value: "machine", label: "By machine" },
  ];

  // The first one empties it, and only the next one closes the panel.
  function key(event: KeyboardEvent) {
    if (event.key !== "Escape" || !filters.q) return;
    event.preventDefault();
    filters.set({ q: "" });
  }
</script>

<div class="flex flex-wrap items-center gap-2">
  <div class="relative w-full mid:w-auto mid:max-w-60 mid:min-w-40 mid:flex-1">
    <Search size={16} aria-hidden="true" class="pointer-events-none absolute inset-y-0 left-3 my-auto text-muted" />
    <input
      type="search"
      data-filter
      aria-label="Filter by name, image or folder"
      placeholder="Filter"
      autocapitalize="off"
      autocomplete="off"
      spellcheck="false"
      onkeydown={key}
      bind:value={() => filters.q, (q) => filters.set({ q })}
      class="h-11 w-full rounded-box border border-line-field bg-surface pr-2 pl-9 placeholder:text-muted mid:h-9.5"
    />
  </div>
  {#if machines.all.length > 1}
    <Select label="Show machine" options={places} value={filters.machine} change={(machine) => filters.set({ machine })} />
  {/if}
  <Select label="Show kind" options={kinds} value={filters.show} change={(show) => filters.set({ show })} />
  <Select label="Group by" options={BY} value={filters.by} change={(by) => filters.set({ by })} />
  {#if trouble > 0 || filters.trouble}
    <button
      type="button"
      aria-pressed={filters.trouble}
      onclick={() => filters.set({ trouble: filters.trouble ? "" : "1" })}
      title="Only what has failed, keeps restarting or isn't loaded"
      class="h-11 rounded-box border border-line-strong bg-surface px-3 font-medium whitespace-nowrap hover:bg-raised aria-pressed:border-accent aria-pressed:bg-accent-soft mid:h-9.5"
    >
      Problems <span class="text-muted tabular-nums">{trouble}</span>
    </button>
  {/if}
</div>
