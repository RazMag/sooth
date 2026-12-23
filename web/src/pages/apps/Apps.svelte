<script lang="ts">
  import { machines } from "../../state/machines.svelte.ts";
  import { plural, statusOf } from "../../status.ts";
  import Status from "../../ui/Status.svelte";
  import MachineNotice from "../MachineNotice.svelte";
  import { folders } from "./folders.ts";

  const all = $derived(folders(machines.all));
  const total = $derived(all.reduce((sum, folder) => sum + folder.units.length, 0));
  const waiting = $derived(
    machines.link === "connecting" || machines.all.some((m) => m.link.state === "connecting"),
  );
  /** Name and image are one cell, so that a phone can show them as two lines. */
  const COLUMNS = "mid:grid mid:grid-cols-[2fr_3fr] mid:gap-4";
  const name = (file: string) => file.slice(0, file.lastIndexOf("."));
</script>

<h1>Apps</h1>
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
        <colgroup><col /><col class="w-36" /></colgroup>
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
              <tr
                class={[
                  "h-14 border-t border-line mid:h-11.25",
                  old && "text-muted",
                  !old && status.tone === "bad" && "bg-bad-soft",
                  !old && status.tone === "warn" && "bg-warn-soft",
                ]}
              >
                <td class="px-4">
                  <div class={COLUMNS}>
                    <div class="truncate font-bold" title={unit.file}>{name(unit.file)}</div>
                    <div class="truncate text-label text-muted mid:text-body" title={unit.image}>
                      {unit.image ?? ""}
                    </div>
                  </div>
                </td>
                <td class="px-4"><Status {...status} {old} /></td>
              </tr>
            {/each}
          </tbody>
        {/each}
      </table>
    </div>
  {:else if !waiting && machines.link === "open" && machines.all.some((m) => m.facts)}
    <p>There are no containers yet. Add a quadlet to a machine and it shows up here.</p>
  {/if}
</div>
