<script lang="ts">
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import { machineHref, router } from "../../router.svelte.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { screen } from "../../state/screen.svelte.ts";
  import { ago, health, linkStatus, running } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Status from "../../ui/Status.svelte";
  import AddMachine from "./AddMachine.svelte";
  import MachineDetails from "./MachineDetails.svelte";

  const old = $derived(machines.link === "lost");
  /** With room for both, the first one is shown without being asked for. */
  const id = $derived(router.machine ?? (screen.mid ? machines.all[0]?.id : undefined));
  const machine = $derived(machines.all.find((m) => m.id === id));

  let adding = $state(false);

  // On a phone one takes the place of the other: the focus goes along.
  let list = $state<HTMLElement>();
  let last: string | undefined;
  $effect(() => {
    const at = router.machine;
    if (screen.mid) return;
    if (at) document.querySelector<HTMLElement>("main [data-title]")?.focus();
    else if (last) list?.querySelector<HTMLElement>(`[href="${CSS.escape(machineHref(last))}"]`)?.focus();
    last = at ?? undefined;
  });
</script>

<div class="mid:grid mid:grid-cols-[17rem_minmax(0,1fr)] mid:gap-6 wide:grid-cols-[20rem_minmax(0,1fr)]">
  <div bind:this={list} class={router.machine ? "hidden mid:block" : ""}>
    <div class="flex items-center justify-between gap-4">
      <h1>Machines</h1>
      {#if machines.all.length > 0}<Button look="main" onclick={() => (adding = true)}>Add machine</Button>{/if}
    </div>
    {#if machines.all.length > 0}
      <ul class="mt-4 overflow-hidden rounded-box border border-line-strong bg-surface">
        {#each machines.all as m (m.id)}
          {const wrong = $derived(m.link.state === "online" && m.facts ? health(m.facts).find(({ ok }) => !ok) : undefined)}
          <li class="border-b border-line last:border-0">
            <a
              href={machineHref(m.id)}
              aria-current={m.id === id ? "true" : undefined}
              class="block px-4 py-2.5 -outline-offset-2 hover:bg-raised mid:aria-[current=true]:bg-accent-soft"
            >
              <span class="flex items-center justify-between gap-3">
                <span class="truncate font-medium" title={m.id}>{m.id}</span>
                <Status {...linkStatus(m.link)} {old} />
              </span>
              <span class="block truncate text-label text-muted">
                {#if m.link.state === "offline"}
                  {m.facts ? `Last seen ${ago(m.link.since, clock.now)}` : "Never seen"}
                {:else if wrong}
                  {wrong.name}: {wrong.word.toLowerCase()}
                {:else if m.facts}
                  {running(m)}
                {:else}
                  Connecting…
                {/if}
              </span>
            </a>
          </li>
        {/each}
      </ul>
      {#if machines.all.length === 1}
        <p class="mt-3 text-label text-muted">
          Sooth can look after other machines too, over SSH. Nothing has to be installed on them.
        </p>
      {/if}
    {:else}
      <p class="text-muted">Connecting…</p>
    {/if}
  </div>
  {#if id}
    <div class="min-w-0 max-w-220">
      <a href="/machines" class="mb-2 inline-flex min-h-11 items-center gap-1.5 font-medium text-accent mid:hidden">
        <ArrowLeft size={18} aria-hidden="true" /> Machines
      </a>
      {#if machine}
        <!-- Another machine has other dialogs and other problems. -->
        {#key id}<MachineDetails {machine} />{/key}
      {:else if machines.link === "connecting"}
        <p class="text-muted">Connecting…</p>
      {:else}
        <p tabindex="-1" class="outline-none" data-title>There is no machine called {id}.</p>
      {/if}
    </div>
  {/if}
</div>

{#if adding}<AddMachine close={() => (adding = false)} />{/if}
