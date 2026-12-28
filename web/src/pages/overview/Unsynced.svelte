<script lang="ts">
  import { untrack } from "svelte";
  import { machineHref } from "../../router.svelte.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { Syncs } from "../../state/syncs.svelte.ts";
  import { plural } from "../../status.ts";
  import { isSilent, newsOf, TITLES } from "../machines/syncs.ts";
  import Notice from "../../ui/Notice.svelte";

  const syncs = new Syncs();
  /** Which machines have some, and whether there may be news of them. */
  const news = $derived(
    JSON.stringify(machines.all.filter(({ link }) => link.state === "online").map((m) => [m.id, newsOf(m)]).filter(([, news]) => news)),
  );
  $effect(() => {
    void clock.now;
    if (document.hidden) return;
    const ids = (JSON.parse(news) as [string, string][]).map(([id]) => id);
    // If they can't be read, their own page says why.
    untrack(() => ids.forEach((id) => void syncs.load(id)));
  });
  const unsynced = $derived(
    machines.all.flatMap((machine) =>
      machine.link.state !== "online"
        ? []
        : (syncs.all[machine.id]?.syncs ?? []).flatMap((sync) => {
            const silent = isSilent(sync, machine.units.find(({ file }) => file === sync.file));
            const what = silent ? "The sync can't begin" : sync.failures[0] && TITLES[sync.failures[0].step];
            return what ? [{ machine: machine.id, folder: sync.folder, what }] : [];
          }),
    ),
  );
</script>

<!-- The folders whose last sync went wrong. -->
{#if unsynced.length > 0}
  <Notice tone="warn" title="{plural(unsynced.length, "folder")} not up to date with git">
    <ul class="mt-1">
      {#each unsynced as { machine, folder, what } (`${machine}/${folder}`)}
        <li>
          <a href={machineHref(machine, "syncs")} class="flex min-h-11 items-center wrap-anywhere hover:underline mid:min-h-7">
            {folder} on {machine}: {what.charAt(0).toLowerCase() + what.slice(1)}
          </a>
        </li>
      {/each}
    </ul>
  </Notice>
{/if}
