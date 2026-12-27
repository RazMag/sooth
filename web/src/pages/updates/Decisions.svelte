<script lang="ts">
  import type { Machine } from "../../api/types.ts";
  import { unitHref } from "../../router.svelte.ts";
  import { switching } from "../../state/switching.svelte.ts";
  import { nameOf } from "../../status.ts";
  import { type Decision, described, shortImage, version } from "../../updates.ts";
  import Button from "../../ui/Button.svelte";

  interface Props {
    all: Decision[];
    online: (machine: Machine) => boolean;
    checking: (machine: string) => boolean;
    choose: (decision: Decision) => void;
  }
  let { all, online, checking, choose }: Props = $props();
</script>

{#if all.length > 0}
  <section class="mt-4 mb-8" aria-labelledby="new-versions">
    <h2 id="new-versions" class="text-heading font-bold">New versions <span class="font-normal text-muted">{all.length}</span></h2>
    <p class="mt-1 max-w-150 text-muted">
      These need another tag, so podman never gets them by itself. Some need work by hand, so read what has changed first.
    </p>
    <ul class="mt-3 rounded-box border border-line-strong bg-surface">
      {#each all as decision (decision.key)}
        {const { image, page, upgrades, containers } = $derived(decision)}
        {const { name } = $derived(shortImage(image))}
        {const old = $derived(!containers.some(({ machine }) => online(machine)))}
        {const busy = $derived(containers.every(({ machine, unit }) => switching.has(machine.id, unit.file)))}
        <li class={["border-b border-line px-4 py-3 last:border-0", old && "text-muted"]}>
          <div class="flex flex-wrap items-center justify-between gap-x-6 gap-y-2">
            <div class="min-w-0 flex-1 basis-60">
              <h3 class="font-bold wrap-anywhere">{name} {described(upgrades[0]!)}</h3>
              {#if page}
                <a href={page.url} target="_blank" rel="noreferrer" class="text-label underline">
                  {page.releases ? "Release notes" : "About the image"}<span class="sr-only"> of {name}, in a new tab</span>
                </a>
              {/if}
            </div>
            <Button disabled={old} {busy} onclick={() => choose(decision)}>
              {busy ? "Switching…" : "Review switch…"}<span class="sr-only"> of {name}</span>
            </Button>
          </div>
          <ul class="mt-2 text-label">
            {#each containers as { machine, unit, image } (`${machine.id}/${unit.file}`)}
              {const running = $derived(version(unit, image, checking(machine.id)))}
              <li>
                <a href={unitHref({ machine: machine.id, file: unit.file })} class="font-medium wrap-anywhere hover:underline">{nameOf(unit.file)}</a>
                <span class="text-muted">on {machine.id} · tag {shortImage(unit.runs!).tag}{#if running}{" · "}{running}{/if}{#if !online(machine)}{" · offline"}{/if}</span>
              </li>
            {/each}
          </ul>
        </li>
      {/each}
    </ul>
  </section>
{/if}
