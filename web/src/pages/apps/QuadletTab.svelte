<script lang="ts">
  import { Problem, unitDetails } from "../../api/client.ts";
  import type { Unit, UnitDetails } from "../../api/types.ts";
  import { highlight } from "../../highlight.ts";
  import type { UnitAddress } from "../../router.svelte.ts";
  import { actions } from "../../state/actions.svelte.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import { allowed, nameOf } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import CodeBox from "../../ui/CodeBox.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Complaints from "./Complaints.svelte";
  import QuadletEditor from "./QuadletEditor.svelte";
  import UnitLinks from "./UnitLinks.svelte";

  interface Props {
    address: UnitAddress;
    unit: Unit;
    /** Whether the machine can be asked. */
    online: boolean;
  }
  let { address, unit, online }: Props = $props();

  let details = $state.raw<UnitDetails>();
  let failed = $state.raw<Error>();
  let attempt = $state(0);
  /** After saving, until the next edit. */
  let saved = $state.raw<{ restart: boolean; problem?: Error }>();

  // The event stream has no text, but it replaces the unit when that changes.
  $effect(() => {
    void attempt;
    let current = true;
    unitDetails(address.machine, unit.file).then(
      (found) => {
        if (!current) return;
        [details, failed] = [found, undefined];
        if (edit.is(address)) edit.seen(found);
      },
      (problem: Error) => {
        if (current) failed = problem;
      },
    );
    return () => (current = false);
  });

  const wrong = $derived(details?.problems.map((p) => p.line) ?? []);
  const path = $derived(unit.folder ? `${unit.folder}/${unit.file}` : unit.file);
  const restartable = $derived(allowed(unit.state).includes("restart"));
  const running = $derived(restartable && unit.state?.active !== "failed");

  function begin() {
    saved = undefined;
    if (details) edit.begin(address, details);
  }

  async function save(restart: boolean) {
    if (!(await edit.save())) return;
    const problem = edit.failure;
    // The new text first, or the old one would be shown for a moment.
    details = await unitDetails(address.machine, unit.file).catch(() => details);
    edit.close();
    saved = { restart, problem };
    if (restart && !problem) void actions.run(address, "restart");
  }
</script>

<div class="flex flex-col gap-4">
  {#if failed}
    <Notice tone="bad" title="Can't show the file">
      {#if failed instanceof Problem && failed.code === "noAnswer"}
        <!-- Our own words: there was nobody to say it. -->
        <p>{failed.message}</p>
      {:else}
        <ErrorText text={failed.message} />
      {/if}
      <div class="mt-2"><Button onclick={() => attempt++}>Try again</Button></div>
    </Notice>
  {/if}
  <!-- Always there, or a screen reader wouldn't notice the text appearing. -->
  <div role="status" class="empty:hidden">
    {#if saved?.problem}
      <Notice tone="bad" title="Saved, but systemd still uses the old version">
        <ErrorText text={saved.problem.message} />
      </Notice>
    {:else if saved}
      <p class="rounded-box bg-accent-soft px-4 py-2">
        Saved.{#if running && !saved.restart}{" "}{nameOf(unit.file)} uses the old version until you restart it.{/if}
      </p>
    {/if}
  </div>
  {#if edit.is(address)}
    <QuadletEditor machine={address.machine} {path} then={restartable ? "restart" : undefined} {save} />
  {:else if details}
    {#if details.problems.length > 0}
      <Notice tone="bad" title="Podman can't read this file">
        <Complaints all={details.problems} />
        <p class="mt-1">Until this is fixed, podman ignores every quadlet in the same folder.</p>
      </Notice>
    {/if}
    <CodeBox name={path} lines={highlight(details.text)} {wrong}>
      {#snippet action()}
        <Button onclick={begin} disabled={!online}>Edit</Button>
      {/snippet}
    </CodeBox>
    {#each [{ title: "Uses", files: details.uses }, { title: "Used by", files: details.usedBy }] as { title, files }}
      {#if files.length > 0}
        <section>
          <h3 class="text-label font-medium text-muted">{title}</h3>
          <UnitLinks machine={address.machine} {files} />
        </section>
      {/if}
    {/each}
  {/if}
</div>
