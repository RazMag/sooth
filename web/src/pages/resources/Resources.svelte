<script lang="ts">
  import ArrowLeft from "@lucide/svelte/icons/arrow-left";
  import { onDestroy, onMount, untrack } from "svelte";
  import type { Machine } from "../../api/types.ts";
  import { doing } from "../../backups.ts";
  import { canAdd, KINDS, RESOURCES, type Resource, type ResourceKind, resources } from "../../resources.ts";
  import { type ResourceAddress, resourceHref, router } from "../../router.svelte.ts";
  import { Copies, jobs } from "../../state/backups.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { screen } from "../../state/screen.svelte.ts";
  import { plural } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import { focusTitle } from "../../ui/focus.ts";
  import Notice from "../../ui/Notice.svelte";
  import Status from "../../ui/Status.svelte";
  import Details from "./Details.svelte";
  import Dialogs, { type Asked } from "./Dialogs.svelte";
  import Table from "./Table.svelte";
  import UnknownPorts from "./UnknownPorts.svelte";

  let { address }: { address: ResourceAddress } = $props();

  /** With room for more than the kinds, the first one is shown without being asked for. */
  const kind = $derived(address.kind ?? (screen.mid ? KINDS[0] : undefined));
  const live = (machine: Machine) => machines.link !== "lost" && machine.link.state === "online";
  const all = $derived(Object.fromEntries(KINDS.map((kind) => [kind, resources(kind, machines.all).map(withCopies)])) as Record<ResourceKind, Resource[]>);
  const open = $derived(all[kind ?? "secrets"].find((one) => one.name === address.name && one.machine.id === address.machine));

  const copies = new Copies();
  onDestroy(() => copies.stop());
  function withCopies(resource: Resource): Resource {
    const { kind, name, machine } = resource;
    const job = kind === "volumes" ? jobs.of(machine.id, name) : undefined;
    const known = kind === "volumes" ? copies.all[machine.id] : undefined;
    if (!known && !job) return resource;
    const { found, failed } = known ?? {};
    const problem = failed ?? (found?.problem ? new Error(found.problem) : undefined);
    return { ...resource, copies: { files: found?.files.filter(({ volume }) => volume === name) ?? [], problem, doing: job && !job.over ? doing(job) : undefined } };
  }
  /** Those to ask for their backups, and again when something was backed up. */
  const asking = $derived(
    kind !== "volumes" ? "[]" : JSON.stringify(machines.all.filter(live).map(({ id }) => [id, jobs.all.filter((job) => job.machine === id && job.over).map((job) => job.id)])),
  );
  $effect(() => {
    const ids = (JSON.parse(asking) as [string, number[]][]).map(([id]) => id);
    untrack(() => ids.forEach((id) => void copies.load(id)));
  });

  /** Of a machine that is away nobody knows it. */
  const wrong = (kind: ResourceKind) => all[kind].filter((one) => one.problem && live(one.machine));

  const q = $derived(router.query.get("q") ?? "");
  const words = $derived(q.toLowerCase().split(/\s+/).filter(Boolean));
  const shown = $derived(
    all[kind ?? "secrets"].filter((one) => {
      const about = [one.name, one.label, one.machine.id, one.variable?.value, one.login?.user, ...one.users.map(({ file }) => file), ...(one.opened ?? []).map(({ unit }) => unit.file)].join(" ").toLowerCase();
      return words.every((word) => about.includes(word));
    }),
  );
  const href = (to: ResourceAddress) => resourceHref(to) + (q ? `?${new URLSearchParams({ q })}` : "");
  const reading = $derived(machines.all.filter((m) => m.link.state !== "offline" && !(kind === "ports" ? m.facts : m.supplies)));
  /** Podman isn't asked for the others. */
  const unread = $derived(kind !== "secrets" && kind !== "registries" && kind !== "volumes" ? [] : machines.all.filter((m) => live(m) && m.supplies?.problem));

  let asked = $state.raw<Asked>();
  /** What has just been changed, for as long as it's open. */
  let changed = $state.raw<{ machine: string; name: string }>();

  // Where the keyboard goes on when one takes the place of the other.
  let page: HTMLElement;
  let last: string | undefined;
  $effect(() => {
    const here = resourceHref(address);
    const back = last;
    last = here;
    if (back === undefined || back === here) return;
    const row = page.querySelector<HTMLElement>(`a[href^="${CSS.escape(back)}"]`);
    const title = page.querySelector<HTMLElement>("[data-title]");
    if (back.startsWith(here) && row?.offsetParent) row.focus();
    else if (page.querySelector("[data-list]")?.checkVisibility() !== true || !screen.mid) title?.focus();
  });

  // This page comes a moment later than the others, when what led here is gone.
  onMount(() => {
    if (router.moved && document.activeElement === document.body) focusTitle();
  });

  function done(to: { kind: ResourceKind; machine: string; name: string }) {
    asked = undefined;
    changed = to;
    router.go(href(to));
  }

  function key(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.defaultPrevented || !address.name) return;
    router.go(href({ kind }));
  }
</script>

<svelte:window onkeydown={key} />

{#snippet back(to: ResourceAddress, label: string, look: string)}
  <a href={href(to)} class={["mb-2 inline-flex min-h-11 items-center gap-1.5 font-medium text-accent", look]}>
    <ArrowLeft size={18} aria-hidden="true" /> {label}
  </a>
{/snippet}

<div
  bind:this={page}
  class={[
    "mid:grid mid:gap-6",
    address.name
      ? "mid:grid-cols-[12rem_minmax(0,1fr)] wide:grid-cols-[12rem_minmax(0,2fr)_minmax(0,3fr)]"
      : "mid:grid-cols-[12rem_minmax(0,1fr)]",
  ]}
>
  <nav aria-label="Kinds" class={address.kind ? "hidden mid:block" : ""}>
    <h1>Resources</h1>
    <ul class="mt-4 max-mid:overflow-hidden max-mid:rounded-box max-mid:border max-mid:border-line-strong max-mid:bg-surface">
      {#each KINDS as one (one)}
        {const problems = $derived(wrong(one).length)}
        <li class="max-mid:border-b max-mid:border-line max-mid:last:border-0">
          <a
            href={resourceHref({ kind: one })}
            aria-current={one === kind ? "page" : undefined}
            class="block px-4 py-2.5 -outline-offset-2 hover:bg-raised mid:rounded-box mid:px-3 mid:py-2 mid:aria-[current=page]:bg-accent-soft"
          >
            <span class="flex justify-between gap-3">
              <span class="font-medium">{RESOURCES[one].label}</span>
              <span class="text-muted tabular-nums">{all[one].filter((r) => r.problem !== "Missing").length}</span>
            </span>
            {#if problems > 0}
              <span class="block text-label"><Status word="{problems} {RESOURCES[one].mark}" tone="warn" /></span>
            {/if}
          </a>
        </li>
      {/each}
    </ul>
  </nav>

  {#if kind}
    {const about = $derived(RESOURCES[kind])}
    <section data-list class={["min-w-0", address.name ? "hidden wide:block" : !address.kind && "max-mid:hidden"]} aria-label={about.label}>
      {@render back({}, "Resources", "mid:hidden")}
      <div class="flex flex-wrap items-center justify-between gap-3">
        <h2 class="text-panel tracking-[-0.015em] outline-none" tabindex="-1" data-title={address.name ? undefined : ""}>{about.label}</h2>
        {#if canAdd(kind)}
          {const one = $derived(kind)}
          <Button
            look={address.name ? "normal" : "main"}
            disabled={!machines.all.some((m) => live(m) && m.supplies)}
            onclick={() => (asked = { what: "add", kind: one })}
          >
            {RESOURCES[one].add}
          </Button>
        {/if}
      </div>
      <div class="mt-4 flex flex-col gap-4">
        {#each unread as machine (machine.id)}
          <Notice tone="warn" title={kind === "secrets" || kind === "volumes" ? `Can't read the ${kind} on ${machine.id}` : `Podman doesn't work on ${machine.id}`}>
            <ErrorText text={machine.supplies!.problem!} />
          </Notice>
        {/each}
        {#if all[kind].length > 0}
          <input
            type="search"
            aria-label="Filter by name, machine or container"
            placeholder="Filter"
            autocapitalize="off"
            autocomplete="off"
            spellcheck="false"
            bind:value={() => q, (q) => router.go(resourceHref(address) + (q ? `?${new URLSearchParams({ q })}` : ""), { replace: true })}
            class="h-11 w-full rounded-box border border-line-field bg-surface px-3 placeholder:text-muted mid:h-9.5 mid:max-w-60"
          />
          {#if shown.length > 0}
            <Table all={shown} {kind} {address} {href} {live} compact={!screen.wide || address.name !== undefined} />
          {:else}
            <p class="text-muted">Nothing matches.</p>
          {/if}
        {:else if machines.link === "connecting" || reading.length > 0}
          <p class="text-muted">Looking…</p>
        {:else}
          <p>There are no {about.one}s{machines.all.length > 1 ? " on any machine" : ""} yet.</p>
        {/if}
        {#if kind === "ports" && !q}<UnknownPorts {live} />{/if}
        <!-- Where the first one is made, or once one knows them. -->
        <p class="max-w-150 text-label text-muted">{about.what}</p>
        {#if all[kind].length > 0 && reading.length > 0}
          <p class="text-label text-muted" role="status">Still looking at {plural(reading.length, "machine")}…</p>
        {/if}
      </div>
    </section>
    {#if address.name && address.machine}
      <section class="min-w-0" aria-label="About {open?.label ?? address.name}">
        {@render back({ kind }, about.label, "wide:hidden")}
        <!-- Another one has other dialogs, and what was shown is forgotten. -->
        {#key resourceHref(address)}
          <Details
            address={{ machine: address.machine, name: address.name }}
            {kind}
            resource={open}
            changed={changed?.machine === address.machine && changed.name === address.name}
            close={href({ kind })}
            ask={(what) => (asked = what)}
            {copies}
          />
        {/key}
      </section>
    {/if}
  {/if}
</div>

{#if asked}
  {const now = $derived(asked)}
  <Dialogs asked={now} {done} close={() => (asked = undefined)} />
{/if}
