<script lang="ts">
  import { untrack } from "svelte";
  import { SvelteMap } from "svelte/reactivity";
  import { machineActivity } from "../../api/client.ts";
  import type { Happened, Machine } from "../../api/types.ts";
  import { machineHref, unitHref } from "../../router.svelte.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { ago } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import LoadProblem from "../apps/LoadProblem.svelte";
  import { type Entry, more, named, told, what } from "./activity.ts";

  let { online }: { online: Machine[] } = $props();

  /** By machine. An error is why it isn't newer. */
  const known = new SvelteMap<string, { all?: Happened[]; failed?: Error }>();
  const FIRST = 8;
  let shown = $state(FIRST);

  async function load(id: string) {
    try {
      known.set(id, { all: await machineActivity(id) });
    } catch (e) {
      known.set(id, { all: known.get(id)?.all, failed: e as Error });
    }
  }

  /** What each unit is doing: once that has changed there may be more to tell. */
  const news = $derived(JSON.stringify(online.map(({ id, units }) => [id, units.map(({ state }) => `${state?.active} ${state?.sub}`).join()])));
  const seen = new Map<string, string>();
  /** The journal is a little behind, and often more follows at once. */
  const WAIT = 2_000;
  $effect(() => {
    const changed = (JSON.parse(news) as [string, string][]).filter(([id, state]) => seen.get(id) !== state);
    const timers = changed.map(([id, state]) =>
      setTimeout(() => {
        seen.set(id, state);
        untrack(() => void load(id));
      }, seen.has(id) ? WAIT : 0),
    );
    return () => timers.forEach(clearTimeout);
  });

  const lines = $derived(
    told(online.flatMap(({ id }): Entry[] => (known.get(id)?.all ?? []).map((one) => ({ ...one, machine: id })))),
  );
  const loading = $derived(online.some(({ id }) => !known.has(id)));
  const href = (entry: Entry) =>
    entry.what === "synced" ? machineHref(entry.machine, "syncs") : unitHref({ machine: entry.machine, file: entry.name }, { tab: entry.what === "failed" ? "logs" : null });
  const DOTS: Partial<Record<Happened["what"], string>> = { failed: "bg-bad", wentBack: "bg-warn" };
</script>

<section aria-labelledby="activity" class="min-w-0">
  <h2 id="activity">Activity</h2>
  <p class="mt-1 text-muted">What happened in the last 7 days, as far as the machines' logs go back.</p>
  <div class="mt-3 flex flex-col gap-3">
    {#each online as { id } (id)}
      {const failed = $derived(known.get(id)?.failed)}
      {#if failed}<LoadProblem title="Can't read what happened on {id}" problem={failed} again={() => void load(id)} />{/if}
    {/each}
    {#if lines.length > 0}
      <ul class="rounded-box border border-line-strong bg-surface">
        {#each lines.slice(0, shown) as { key, at, all } (key)}
          {const first = $derived(all[0]!)}
          {const several = $derived(all.length > 1)}
          {const besides = $derived(several ? all.map(named).join(", ") : more(first))}
          <li class="flex gap-3 border-b border-line px-4 py-2.5 last:border-0">
            <span class={["mt-2 size-2 shrink-0 rounded-full", DOTS[first.what] ?? "bg-line-field"]}></span>
            <div class="min-w-0 flex-1">
              <p class="wrap-anywhere">
                {#if several}<span class="font-bold">{all.length} containers</span>{:else}<a href={href(first)} class="font-bold hover:underline">{named(first)}</a>{/if}
                {what(first, several)}
              </p>
              {#if besides}<p class="text-label text-muted wrap-anywhere">{besides}</p>{/if}
            </div>
            <p class="shrink-0 text-right text-label text-muted">
              <time datetime={new Date(at).toISOString()} title={new Date(at).toLocaleString("en-GB")}>{ago(at, clock.now)}</time>
              {#if machines.all.length > 1}<br />{first.machine}{/if}
            </p>
          </li>
        {/each}
      </ul>
      {#if lines.length > shown}
        <div><Button onclick={() => (shown += 3 * FIRST)}>Show more</Button></div>
      {/if}
    {:else if loading}
      <p class="text-muted">Loading…</p>
    {:else if online.length > 0}
      <p class="text-muted">Nothing happened.</p>
    {:else}
      <p class="text-muted">No machine is online, so sooth can't ask.</p>
    {/if}
  </div>
</section>
