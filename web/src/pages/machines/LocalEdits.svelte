<script lang="ts">
  import { localEdits, settleEdits } from "../../api/client.ts";
  import type { Committed, GitSync, GitTarget, LocalEdit } from "../../api/types.ts";
  import { diff } from "../../diff.ts";
  import { plural } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Diff from "../../ui/Diff.svelte";
  import Path from "../../ui/Path.svelte";
  import ConfirmDialog from "../apps/ConfirmDialog.svelte";
  import LoadProblem from "../apps/LoadProblem.svelte";
  import MessageField from "../apps/MessageField.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import { list, nameIn } from "../apps/shared.ts";

  interface Props {
    machine: string;
    sync: GitSync;
    /** Whether the machine can't be asked. */
    old: boolean;
    /** Reads anew how the sync is. */
    reload: () => Promise<void>;
    /** Has the page show how it goes on: this one is gone as soon as nothing is in the way any more. */
    committed: (commit: Committed) => void;
  }
  let { machine, sync, old, reload, committed }: Props = $props();

  let edits = $state.raw<LocalEdit[]>();
  /** Who gets them too. */
  let shared = $state.raw<GitTarget[]>([]);
  let failed = $state.raw<Error>();
  let problem = $state.raw<Error>();
  let busy = $state(false);
  let discarding = $state(false);
  /** Null until someone types another one. */
  let typed = $state<string | null>(null);

  const name = (path: string) => path.split("/").at(-1);
  const message = $derived(
    typed ?? (edits?.length === 1 ? `Change ${name(edits[0]!.path)}, as on ${machine}` : `Change ${edits?.length} files, as on ${machine}`),
  );
  const newer = $derived(edits?.some((edit) => edit.newer) ?? false);
  const binary = $derived(edits?.some((edit) => !edit.isText) ?? false);

  async function look() {
    try {
      const found = await localEdits(machine, sync.file);
      edits = found.files;
      shared = found.shared;
      failed = undefined;
    } catch (e) {
      failed = e as Error;
    }
  }
  void look();

  const files = () => edits!.map(({ path, hash }) => ({ path, hash }));

  async function save() {
    if (busy) return;
    [busy, problem] = [true, undefined];
    try {
      committed((await settleEdits(machine, sync.file, { files: files(), message }))!);
    } catch (e) {
      problem = e as Error;
      // Someone may still be at it.
      await look();
    }
    busy = false;
  }
</script>

<div class="flex flex-col gap-4">
  {#if failed}<LoadProblem title="Can't show what was changed" problem={failed} again={look} />{/if}
  {#if edits}
    {#each edits as edit (edit.path)}
      <div class="overflow-clip rounded-box border border-line-strong">
        <p class="border-b border-line bg-raised px-4 py-2 text-label"><Path path={edit.path} /></p>
        {#if !edit.isText}
          <p class="px-4 py-3">It isn't text, or it's too large, so sooth can't show it.</p>
        {:else}
          {#if edit.after === null}<p class="px-4 pt-3">It was deleted on {machine}.</p>{/if}
          <Diff lines={diff(edit.before ?? "", edit.after ?? "")} />
        {/if}
      </div>
    {:else}
      <p class="text-muted">Nothing is changed any more. Sync now, to go on.</p>
    {/each}
    {#if edits.length > 0}
      {#if newer}
        <p>
          The repository has a newer version of {edits.length === 1 ? "this file" : "one of them"}, so this can't be committed as it
          is. Copy what you need, discard it here, and then edit the file in Apps.
        </p>
      {:else if binary}
        <p>Sooth can only commit text. Commit this another way, or discard it.</p>
      {:else}
        {#if shared.length > 0}<p>If you commit it, {list(shared.map((one) => nameIn(one, [...shared, { machine, sync: sync.file, folder: sync.folder }])))} {shared.length === 1 ? "gets" : "get"} it too.</p>{/if}
        <MessageField bind:value={() => message, (to) => (typed = to)} />
      {/if}
      {#if problem}<ProblemNotice title="Can't commit it" {problem} />{/if}
      <div class="flex flex-wrap gap-2">
        {#if !newer && !binary}
          <Button look="main" onclick={save} {busy} disabled={old || !message.trim()}>{busy ? "Committing…" : "Commit"}</Button>
        {/if}
        <Button onclick={() => (discarding = true)} disabled={old || busy}>Discard</Button>
      </div>
    {/if}
  {:else if !failed}
    <p class="text-muted">Looking at what was changed…</p>
  {/if}
</div>

{#if discarding && edits}
  {const seen = $derived(files())}
  <ConfirmDialog
    title="what was changed on {machine}"
    words={{ title: "Discard", button: "Discard", doing: "Discarding…" }}
    act={async () => {
      await settleEdits(machine, sync.file, { files: seen });
      await reload();
    }}
    close={() => (discarding = false)}
  >
    <p>
      {plural(edits.length, "file")} in {sync.folder} {edits.length === 1 ? "goes" : "go"} back to what the repository has, and the
      containers that use {edits.length === 1 ? "it" : "them"} are restarted if that matters to them.
    </p>
    <p>Git keeps a copy on {machine}, in the stash of the sync's own repository.</p>
  </ConfirmDialog>
{/if}
