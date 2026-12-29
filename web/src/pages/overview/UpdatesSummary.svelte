<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import type { Machine } from "../../api/types.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import { Updates } from "../../state/updates.svelte.ts";
  import { nameOf, plural } from "../../status.ts";
  import { decisions, shortImage, unwell, waiting } from "../../updates.ts";
  import Status from "../../ui/Status.svelte";

  let { online }: { online: Machine[] } = $props();

  const updates = new Updates();
  onDestroy(() => updates.stop());
  const asked = $derived(JSON.stringify(online.map(({ id, units }) => [id, units.map(({ runs }) => runs)])));
  $effect(() => {
    void clock.now;
    if (document.hidden) return;
    const ids = (JSON.parse(asked) as [string, unknown][]).map(([id]) => id);
    // If they can't be read, their own page says why.
    untrack(() => ids.forEach((id) => void updates.load(id)));
  });

  const of = (id: string) => updates.all[id]?.updates;
  const open = $derived(decisions(online, of));
  /** What podman will do by itself, unless its updates are off. */
  const next = $derived(
    online.flatMap((machine) => {
      const known = of(machine.id);
      return known?.timer?.active === "active" ? waiting(machine, known).map(({ file, image }) => (file ? nameOf(file) : image)) : [];
    }),
  );
  const bad = $derived(online.flatMap((machine) => (of(machine.id) ? unwell(machine, of(machine.id)!) : []).map(({ unit }) => nameOf(unit.file))));
  const checking = $derived(online.some(({ id }) => !updates.all[id] || of(id)?.checking));
  const failed = $derived(online.some(({ id }) => updates.all[id]?.failed));
  const few = (names: string[]) => (names.length > 4 ? `${names.slice(0, 3).join(", ")} and ${names.length - 3} more` : names.join(", "));
</script>

<section aria-labelledby="updates" class="min-w-0">
  <h2 id="updates">Updates</h2>
  <div class="mt-3 flex flex-col gap-3 rounded-box border border-line-strong bg-surface p-4">
    {#if bad.length > 0}
      <div>
        <Status word="{plural(bad.length, "container")} couldn't be updated" tone="warn" />
        <p class="text-label text-muted wrap-anywhere">{few(bad)}</p>
      </div>
    {/if}
    {#if open.length > 0}
      <div>
        <p class="font-medium">{plural(open.length, "image")} {open.length === 1 ? "has" : "have"} a new version</p>
        <p class="text-label text-muted wrap-anywhere">{few(open.map(({ image, upgrades }) => `${shortImage(image).name} ${upgrades[0]!.tag}`))}</p>
      </div>
    {/if}
    {#if next.length > 0}
      <div>
        <p class="font-medium">{plural(next.length, "container")} will be updated by podman</p>
        <p class="text-label text-muted wrap-anywhere">{few(next)}</p>
      </div>
    {/if}
    {#if checking}
      <p class="text-muted">Asking the registries…</p>
    {:else if failed}
      <p class="text-muted">Sooth can't tell for all machines. Updates says why.</p>
    {:else if online.length === 0}
      <p class="text-muted">No machine is online, so sooth can't ask.</p>
    {:else if bad.length + open.length + next.length === 0}
      <p class="text-muted">Nothing new.</p>
    {/if}
    <a href="/updates" class="flex min-h-11 items-center self-start font-medium text-accent hover:underline mid:min-h-0">
      {open.length > 0 ? "Review updates" : "All updates"}
    </a>
  </div>
</section>
