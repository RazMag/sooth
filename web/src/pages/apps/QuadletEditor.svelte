<script lang="ts">
  import { Problem } from "../../api/client.ts";
  import type { Complaint } from "../../api/types.ts";
  import { diff, summary } from "../../diff.ts";
  import type { Editor } from "../../editor/setup.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import Button from "../../ui/Button.svelte";
  import Diff from "../../ui/Diff.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Complaints from "./Complaints.svelte";

  interface Props {
    machine: string;
    /** With its folder. */
    path: string;
    /** Whether it can be restarted, which is what a change needs. */
    restartable: boolean;
    save: (restart: boolean) => void;
  }
  let { machine, path, restartable, save }: Props = $props();

  /** How many complaints fit above the text. */
  const SHOWN = 2;

  let host: HTMLElement;
  let editor = $state.raw<Editor>();
  let broken = $state(false);
  let header = $state<HTMLElement>();
  let title = $state<HTMLElement>();
  /** Asks before throwing something away. */
  let asking = $state(false);
  /** Which button is at work. */
  let restarting = $state(false);

  const lines = $derived(diff(edit.base.text, edit.text));
  const result = $derived(edit.checked?.result);
  const reviewing = $derived(edit.step === "review");
  const readable = $derived(result ? result.problems.length === 0 : true);
  /** The file wouldn't become a service, or something else would be gone. */
  const doubtful = $derived(!!result && result.errors.length + result.lost.length > 0);
  const ready = $derived(edit.checked !== undefined && readable && edit.newer === undefined);

  $effect(() => {
    let gone = false;
    import("../../editor/setup.ts").then(
      ({ open }) => {
        if (gone) return;
        editor = open(host, {
          text: edit.text,
          label: `Text of ${path}`,
          changed: (text) => edit.change(text),
          covered: () => header?.offsetHeight ?? 0,
        });
        editor.focus();
      },
      () => (broken = true),
    );
    return () => {
      gone = true;
      editor?.close();
    };
  });

  // The last ones stay until the text is checked anew, or they would flicker.
  let wrong = $state.raw<Complaint[]>([]);
  $effect(() => {
    if (!result) return;
    const all = [...result.problems, ...result.errors];
    wrong = all;
    editor?.mark(all.flatMap(({ line }) => line ?? []));
  });

  let before = false;
  $effect(() => {
    if (reviewing) title?.focus();
    else if (before) editor?.focus();
    before = reviewing;
  });

  function cancel() {
    if (edit.changed) asking = true;
    else edit.close();
  }

  function finish(restart: boolean) {
    restarting = restart;
    save(restart);
  }

  function key(event: KeyboardEvent) {
    if (event.isComposing) return;
    const review = (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s";
    if (!review && event.key !== "Escape") return;
    event.preventDefault();
    if (review) edit.review();
    else if (edit.saving) return;
    else if (asking) asking = false;
    else if (reviewing) edit.back();
    else if (edit.changed) edit.held = true;
    else edit.close();
  }
</script>

<svelte:window onkeydowncapture={key} />

<div class="flex flex-col gap-4">
  {#if edit.newer !== undefined}
    <div role="alert">
      <Notice
        tone="warn"
        title={edit.newer ? "This file has changed since you began" : "This file is gone"}
      >
        {#if edit.newer}
          <p>Someone or something else changed it on {machine}:</p>
          <div class="my-2 overflow-clip rounded-box border border-line-strong bg-surface text-ink">
            <Diff lines={diff(edit.base.text, edit.newer.text)} />
          </div>
          <p>If you go on, your text replaces that. The review shows what would change.</p>
          <div class="mt-2 flex flex-wrap gap-2">
            <Button onclick={() => edit.rebase()}>Go on with my text</Button>
            <Button onclick={() => edit.close()}>Discard my text</Button>
          </div>
        {:else}
          <p>It was removed from {machine}, so your text can't be saved there. Copy it if you still need it.</p>
        {/if}
      </Notice>
    </div>
  {/if}

  {#if edit.failure}
    <div role="alert">
      <Notice tone="bad" title="Can't save the file">
        {#if edit.failure instanceof Problem && edit.failure.code === "noAnswer"}
          <p>{edit.failure.message}</p>
        {:else}
          <ErrorText text={edit.failure.message} />
        {/if}
      </Notice>
    </div>
  {/if}

  {#if reviewing && result}
    {#if !readable}
      <Notice tone="bad" title="Podman can't read this">
        <Complaints all={result.problems} />
        <p class="mt-1">It would ignore every quadlet in the same folder, so this can't be saved.</p>
      </Notice>
    {/if}
    {#if doubtful}
      <Notice tone="bad" title={result.errors.length > 0 ? "Podman rejects this" : "A service would be gone"}>
        <Complaints all={result.errors} />
        {#if result.lost.length > 0}
          <p class="mt-1 wrap-anywhere">
            If you save it, there is no {result.lost.join(", ")} any more. Stop what is running first.
          </p>
        {/if}
      </Notice>
    {/if}
    {#if result.warnings.length > 0}
      <Notice tone="warn" title="Podman has a warning">
        <Complaints all={result.warnings} />
      </Notice>
    {/if}
  {:else if reviewing && edit.checked?.problem}
    <Notice tone="warn" title="Can't check this with podman">
      <ErrorText text={edit.checked.problem.message} />
      <p>You can still save it unchecked.</p>
    </Notice>
  {/if}

  <!-- Clipped rather than hidden, so that its header can stick. -->
  <div class="overflow-clip rounded-box border border-accent bg-surface">
    <div bind:this={header} class="sticky top-0 z-10 mid:-top-4 border-b border-accent bg-accent-soft px-4 py-2 text-label">
      <div class="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
        <div class="min-w-0">
          <h3 bind:this={title} tabindex="-1" class="font-bold outline-none">
            {reviewing ? "Review changes" : "Editing"}
          </h3>
          <p class="font-mono wrap-anywhere">{path}</p>
        </div>
        <div class="flex flex-wrap gap-2 text-body">
          {#if asking}
            <Button onclick={() => (asking = false)}>Keep editing</Button>
            <Button onclick={() => edit.close()}>Discard changes</Button>
          {:else if reviewing}
            <Button onclick={() => edit.back()} disabled={edit.saving}>Back</Button>
            <Button
              look={restartable && !doubtful ? "normal" : "main"}
              onclick={() => finish(false)}
              busy={edit.saving && !restarting}
              disabled={!ready || (edit.saving && restarting)}
            >
              {edit.saving && !restarting ? "Saving…" : doubtful ? "Save anyway" : "Save"}
            </Button>
            {#if restartable && !doubtful}
              <Button
                look="main"
                onclick={() => finish(true)}
                busy={edit.saving && restarting}
                disabled={!ready || (edit.saving && !restarting)}
              >
                {edit.saving && restarting ? "Saving…" : "Save and restart"}
              </Button>
            {/if}
          {:else}
            <Button onclick={cancel}>Cancel</Button>
            <Button look="main" onclick={() => edit.review()} disabled={!edit.changed}>Review changes</Button>
          {/if}
        </div>
      </div>
      <!-- Here, as the end of a long file is out of sight. -->
      <div role="status" class="mt-1">
        <p>
          {summary(lines)}{#if !edit.checked && edit.changed}<span class="text-muted">. Checking with podman…</span>{/if}
        </p>
        {#if !reviewing && wrong.length > 0}
          <div class="mt-1 text-bad">
            <p class="font-bold">{readable ? "Podman rejects this" : "Podman can't read this"}</p>
            <Complaints all={wrong.slice(0, SHOWN)} />
            {#if wrong.length > SHOWN}<p>and {wrong.length - SHOWN} more</p>{/if}
          </div>
        {/if}
      </div>
      {#if edit.held}
        <p role="alert" class="mt-2 font-bold text-bad">Finish or cancel your edit first.</p>
      {/if}
    </div>
    {#if broken}
      <p class="px-4 py-3">The editor didn't load. Copy what you need and reload the page.</p>
      <pre class="px-4 pb-3 font-mono text-label whitespace-pre-wrap wrap-anywhere">{edit.text}</pre>
    {/if}
    <!-- Only hidden during the review: it knows what can be undone. -->
    <div bind:this={host} class={["min-h-10", reviewing && "hidden"]}></div>
    {#if reviewing}
      <Diff {lines} />
    {/if}
  </div>
</div>
