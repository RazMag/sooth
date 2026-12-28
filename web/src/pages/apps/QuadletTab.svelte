<script lang="ts">
  import { unitDetails } from "../../api/client.ts";
  import type { Machine, Unit, UnitDetails } from "../../api/types.ts";
  import { highlight, link } from "../../highlight.ts";
  import type { UnitAddress } from "../../router.svelte.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import { allowed } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import CodeBox from "../../ui/CodeBox.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Complaints from "./Complaints.svelte";
  import FileEditor from "./FileEditor.svelte";
  import { filters } from "./filters.svelte.ts";
  import LoadProblem from "./LoadProblem.svelte";
  import { finish, type Saved } from "./saving.ts";
  import SavedNotice from "./SavedNotice.svelte";
  import SupplyLinks from "./SupplyLinks.svelte";
  import UnitLinks from "./UnitLinks.svelte";

  interface Props {
    address: UnitAddress;
    machine: Machine;
    unit: Unit;
    /** Whether the machine can be asked. */
    online: boolean;
    /** Whether the file can be changed here. */
    ours: boolean;
  }
  let { address, machine, unit, online, ours }: Props = $props();

  let details = $state.raw<UnitDetails>();
  let failed = $state.raw<Error>();
  let attempt = $state(0);
  /** After saving, until the next edit. */
  let saved = $state.raw<Saved>();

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

  function begin() {
    saved = undefined;
    if (details) edit.begin(address, details);
  }

  async function save(restart: boolean) {
    saved = await finish(address, restart, async () => {
      details = await unitDetails(address.machine, unit.file);
    });
  }
</script>

<div class="flex flex-col gap-4">
  {#if failed}
    <LoadProblem title="Can't show the file" problem={failed} again={() => attempt++} />
  {/if}
  <SavedNotice {saved} {unit} />
  {#if edit.is(address)}
    <FileEditor machine={address.machine} {path} then={restartable && !edit.harmless ? "restart" : undefined} {save} />
  {:else if details}
    {#if details.problems.length > 0}
      <Notice tone="bad" title="Podman can't read this file">
        <Complaints all={details.problems} />
        <p class="mt-1">Until this is fixed, podman ignores every quadlet in the same folder.</p>
      </Notice>
    {/if}
    <CodeBox name={path} lines={link(highlight(details.text), filters.quadlets(address))} {wrong}>
      {#snippet action()}
        <Button onclick={begin} disabled={!online || !ours}>Edit</Button>
      {/snippet}
    </CodeBox>
    <SupplyLinks {machine} {unit} {online} />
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
