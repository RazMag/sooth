<script lang="ts">
  import type { Machine, Unit } from "../../api/types.ts";
  import { missing } from "../../resources.ts";
  import { resourceHref } from "../../router.svelte.ts";
  import Status from "../../ui/Status.svelte";

  let { machine, unit, online }: { machine: Machine; unit: Unit; online: boolean } = $props();

  const lacks = $derived(missing(machine, unit));
  const all = $derived([
    { title: "Secrets", kind: "secrets" as const },
    { title: "Variables", kind: "variables" as const },
  ]);
  /** Not all have a page: some are set by systemd only for this service. */
  const known = $derived(
    new Set([...(machine.supplies?.secrets ?? []), ...(machine.supplies?.variables ?? [])].map(({ name }) => name)),
  );
</script>

<!-- What it gets from its machine. -->
{#each all as { title, kind } (kind)}
  {#if unit[kind].length > 0}
    <section>
      <h3 class="text-label font-medium text-muted">{title}</h3>
      <ul class="flex flex-wrap gap-x-6">
        {#each unit[kind] as name (name)}
          {const gone = $derived(lacks[kind].includes(name))}
          <li class="flex min-h-11 items-center gap-2 mid:min-h-7">
            {#if gone || known.has(name)}
              <a href={resourceHref({ kind, machine: machine.id, name })} class="font-medium text-accent wrap-anywhere hover:underline">{name}</a>
            {:else}
              <span class="wrap-anywhere">{name}</span>
            {/if}
            {#if gone}<Status word="Missing" tone="warn" old={!online} />{/if}
          </li>
        {/each}
      </ul>
    </section>
  {/if}
{/each}
