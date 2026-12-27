<script lang="ts">
  import type { Machine } from "../../api/types.ts";
  import { type UnitAddress, unitHref } from "../../router.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { nameOf } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import Field from "../../ui/Field.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import { review } from "./answers.ts";

  let { live }: { live: (machine: Machine) => boolean } = $props();
  const form = $props.id();

  /** Podman can't say which ports they use. */
  const all = $derived(
    machines.all.filter(live).flatMap(({ id, units }) =>
      units
        .filter((unit) => unit.onHostNetwork && unit.ports.length === 0)
        .map((unit): UnitAddress => ({ machine: id, file: unit.file })),
    ),
  );

  let asked = $state.raw<UnitAddress>();
  let port = $state("");
  let protocol = $state("tcp");
  let busy = $state(false);
  let problem = $state.raw<Error>();

  function ask(unit: UnitAddress) {
    [asked, port, protocol, problem] = [unit, "", "tcp", undefined];
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !asked || !port.trim()) return;
    busy = true;
    problem = undefined;
    try {
      await review(asked, `${port.trim()}/${protocol}`, true);
    } catch (e) {
      problem = e as Error;
    }
    busy = false;
  }
</script>

{#if all.length > 0}
  <section>
    <h3 class="text-label font-medium text-muted">On their machine's network</h3>
    <p class="max-w-150">These containers use ports of their machine directly, and their quadlets don't say which.</p>
    <ul class="mt-2 overflow-hidden rounded-box border border-line-strong bg-surface">
      {#each all as unit (unitHref(unit))}
        <li class="flex items-center justify-between gap-4 border-b border-line px-4 py-1 last:border-0">
          <div class="min-w-0">
            <a href={unitHref(unit)} class="block truncate font-bold hover:underline">{nameOf(unit.file)}</a>
            {#if machines.all.length > 1}<p class="truncate text-label text-muted">{unit.machine}</p>{/if}
          </div>
          <Button onclick={() => ask(unit)}>Say which<span class="sr-only"> port {nameOf(unit.file)} uses</span></Button>
        </li>
      {/each}
    </ul>
  </section>
{/if}

{#if asked}
  {const { file } = $derived(asked)}
  <Dialog title="Which port does {nameOf(file)} use?" close={() => (asked = undefined)} {busy}>
    <form id={form} onsubmit={submit} class="flex gap-3">
      <div class="min-w-0 flex-1">
        <Field label="Port" hint="A number such as 8123, or a range such as 5000-5010.">
          {#snippet children(box)}
            <!-- svelte-ignore a11y_autofocus (that's what it's opened for) -->
            <input {...box} bind:value={port} autofocus required readonly={busy} autocomplete="off" />
          {/snippet}
        </Field>
      </div>
      <Field label="Protocol">
        {#snippet children(box)}
          <select {...box} bind:value={protocol} disabled={busy}>
            <option value="tcp">TCP</option>
            <option value="udp">UDP</option>
          </select>
        {/snippet}
      </Field>
    </form>
    <p class="text-label text-muted">
      Sooth writes it into {file}, as <code>ExposeHostPort=</code>. You see the change before it's saved, and nothing about
      how the container runs changes.
    </p>
    {#if problem}<ProblemNotice title="Can't change that" {problem} />{/if}
    {#snippet buttons()}
      <Button onclick={() => (asked = undefined)} disabled={busy}>Cancel</Button>
      <Button type="submit" {form} look="main" {busy} disabled={!port.trim()}>{busy ? "Looking…" : "Review change"}</Button>
    {/snippet}
  </Dialog>
{/if}
