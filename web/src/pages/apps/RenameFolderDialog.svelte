<script lang="ts">
  import { checkFolder, renameFolder } from "../../api/client.ts";
  import type { Check, Machine } from "../../api/types.ts";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import Field from "../../ui/Field.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Complaints from "./Complaints.svelte";
  import ProblemNotice from "./ProblemNotice.svelte";

  let { machine, folder, close }: { machine: Machine; folder: string; close: () => void } = $props();

  // svelte-ignore state_referenced_locally
  const from = folder;
  let typed = $state(from);
  let busy = $state(false);
  let problem = $state.raw<Error>();
  /** What podman says about it, if there is something to say. */
  let doubts = $state.raw<{ to: string; check: Check }>();

  const to = $derived(typed.trim().replace(/^\/+|\/+$/g, ""));
  const found = $derived(doubts?.to === to ? doubts.check : undefined);

  async function rename(event: SubmitEvent) {
    event.preventDefault();
    if (busy || to === from) return;
    busy = true;
    problem = undefined;
    const change = { folder: from, to };
    try {
      const check = found ? undefined : await checkFolder(machine.id, change);
      if (check && check.errors.length + check.lost.length + check.changed.length > 0) {
        doubts = { to: change.to, check };
      } else {
        await renameFolder(machine.id, change);
        close();
      }
    } catch (e) {
      problem = e as Error;
    }
    busy = false;
  }
  const form = $props.id();
</script>

<Dialog title="Rename {from}" {close} {busy}>
  <form id={form} onsubmit={rename}>
    <Field label="Folder" hint="With a / it goes into another folder, as in media/{from.split('/').at(-1)}">
      {#snippet children(box)}
        <input {...box} bind:value={typed} required autocapitalize="off" autocomplete="off" spellcheck="false" />
      {/snippet}
    </Field>
  </form>
  <p class="text-label text-muted">Everything in it goes along. What is running goes on running.</p>
  {#if found}
    <div role="alert">
      <Notice tone="warn" title="Something would be different then">
        {#if found.changed.length > 0}
          <p class="wrap-anywhere">
            A path that leads into this folder, or out of it, wouldn't be right any more in {found.changed.join(", ")}.
          </p>
        {/if}
        {#if found.lost.length > 0}
          <p class="wrap-anywhere">There would be no {found.lost.join(", ")} any more.</p>
        {/if}
        <Complaints all={found.errors} />
      </Notice>
    </div>
  {/if}
  {#if problem}<ProblemNotice title="Can't rename {from}" {problem} />{/if}

  {#snippet buttons()}
    <Button onclick={close} disabled={busy}>Cancel</Button>
    <Button type="submit" {form} look="main" {busy} disabled={!busy && (to === "" || to === from)}>
      {busy ? "Renaming…" : found ? "Rename anyway" : "Rename"}
    </Button>
  {/snippet}
</Dialog>
