<script lang="ts">
  import { tick, untrack } from "svelte";
  import { Problem } from "../../api/client.ts";
  import type { Complaint } from "../../api/types.ts";
  import { diff, summary } from "../../diff.ts";
  import type { Editor } from "../../editor/setup.ts";
  import type { About } from "../../editor/suggest.ts";
  import { highlight, highlightEnv } from "../../highlight.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { KINDS } from "../../templates.ts";
  import Button from "../../ui/Button.svelte";
  import Diff from "../../ui/Diff.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Path from "../../ui/Path.svelte";
  import Complaints from "./Complaints.svelte";
  import MessageField from "./MessageField.svelte";
  import { alsoFor } from "./shared.ts";

  interface Props {
    machine: string;
    /** With its folder. */
    path: string;
    /** What can be done with the unit right after saving. */
    then?: "restart" | "start";
    /** Whether to do that too. */
    save: (then: boolean) => void;
  }
  let { machine, path, then, save }: Props = $props();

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
  let both = $state(false);

  const lines = $derived(diff(edit.before, edit.text));
  const [verb, doing] = $derived(
    edit.inGit ? ["Commit", "Committing…"] : edit.isNew ? ["Create", "Creating…"] : ["Save", "Saving…"],
  );
  const result = $derived(edit.checked?.result);
  /** What a line podman can't read leads to. */
  const HARM = {
    quadlet: "It would ignore every quadlet in the same folder",
    dropIn: "It would ignore the whole drop-in",
    default: "It would ignore the whole file",
    env: "The container couldn't start",
  };
  const what = $derived(edit.beside?.what ?? "quadlet");
  const reviewing = $derived(edit.step === "review");
  const readable = $derived(result ? result.problems.length === 0 : true);
  /** The file wouldn't become a service, or something else would be gone. */
  const doubtful = $derived(!!result && result.errors.length + result.lost.length > 0);
  const ready = $derived(
    edit.checked !== undefined && readable && edit.newer === undefined && !edit.looking && (!edit.inGit || edit.message.trim() !== ""),
  );
  const from = $derived(edit.git);
  /** Why nothing can be committed now, as far as anyone knows. */
  const refused = $derived(from?.problem?.message ?? from?.found?.problem);
  let access = $state(false);
  const also = $derived(alsoFor(from?.found?.shared ?? [], machine, "changed"));
  /** What the sync does by itself then. */
  const follows = $derived.by(() => {
    if (!edit.inGit || !then) return;
    if (then === "start") return /^(WantedBy|RequiredBy)=/m.test(edit.text) ? then : undefined;
    return what === "env" || result?.changed.length ? then : undefined;
  });

  /** What the suggestions go by. A drop-in is written like its quadlet. */
  function aboutUnit(): About | undefined {
    const file = edit.at?.file ?? "";
    const { beside } = edit;
    const kind = beside?.what === "default" ? beside.kind : KINDS.find(({ kind }) => file.endsWith(`.${kind}`))?.kind;
    const here = () => machines.all.find(({ id }) => id === machine);
    return kind && {
      kind,
      podman: here()?.facts?.podman ?? null,
      quadlets: () => (here()?.units ?? []).map((unit) => unit.file).filter((one) => one !== file),
      secrets: () => (here()?.supplies?.secrets ?? []).map(({ name }) => name),
      variables: () => (here()?.supplies?.variables ?? []).map(({ name }) => name),
    };
  }

  $effect(() => {
    // Another text than what was typed: that is a new beginning.
    void edit.opened;
    let gone = false;
    import("../../editor/setup.ts").then(
      ({ open }) => {
        if (gone) return;
        editor = open(host, {
          text: edit.text,
          highlight: what === "env" ? highlightEnv : highlight,
          about: what === "env" ? undefined : untrack(aboutUnit),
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
      // The button that was pressed is gone too.
      void tick().then(() => {
        if (document.activeElement === document.body) document.querySelector<HTMLElement>("main [data-title]")?.focus();
      });
    };
  });

  // What podman says makes the header higher, and moves the text down.
  $effect(() => {
    if (!header) return;
    let height = header.offsetHeight;
    const observer = new ResizeObserver(() => {
      if (!header) return;
      editor?.moved(header.offsetHeight - height);
      height = header.offsetHeight;
    });
    observer.observe(header);
    return () => observer.disconnect();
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

  function finish(too: boolean) {
    both = too;
    save(too);
  }

  function key(event: KeyboardEvent) {
    if (event.isComposing) return;
    const review = (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s";
    if (!review && event.key !== "Escape") return;
    event.preventDefault();
    if (review) edit.review();
    else if (edit.saving || editor?.closeList()) return;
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
        title={edit.inGit
          ? edit.newer
            ? "The repository has another version"
            : "This file isn't in the repository"
          : edit.newer
            ? "This file has changed since you began"
            : "This file is gone"}
      >
        {#if edit.newer}
          <p>{edit.inGit ? "This is what differs there from the one you began with:" : `Someone or something else changed it on ${machine}:`}</p>
          <div class="my-2 overflow-clip rounded-box border border-line-strong bg-surface text-ink">
            <Diff lines={diff(edit.base.text, edit.newer.text)} />
          </div>
          <p>If you go on, your text replaces that. The review shows what would change.</p>
          <div class="mt-2 flex flex-wrap gap-2">
            <Button onclick={() => edit.rebase()}>Go on with my text</Button>
            <Button onclick={() => edit.close()}>Discard my text</Button>
          </div>
        {:else if edit.inGit}
          <p>
            {machine} has it in a folder that comes from git, but the newest commit doesn't. So your text can't be saved.
            Copy it if you still need it.
          </p>
        {:else}
          <p>It was removed from {machine}, so your text can't be saved there. Copy it if you still need it.</p>
        {/if}
      </Notice>
    </div>
  {/if}

  {#if from && refused}
    <Notice tone="warn" title={from.found?.reached ? "Sooth can't push to the repository" : "Sooth can't reach the repository"}>
      {#if !access}<ErrorText text={refused} />{/if}
      <p>
        {#if edit.inGit}
          {from.folder} comes from git, so nothing in it can be changed before sooth can push there.
        {:else}
          {from.folder} comes from git. If this file is in there too, {machine} doesn't sync the folder any more once you
          save it, until you commit or discard that under Git syncs.
        {/if}
      </p>
      <div class="mt-2">
        {#if access}
          <div class="rounded-box border border-line-strong bg-surface p-4 text-ink">
            {#await import("./PushAccess.svelte") then { default: PushAccess }}
              <PushAccess {machine} sync={from.sync} works={() => void edit.look()} />
            {/await}
          </div>
        {:else}
          <Button onclick={() => (access = true)}>Sooth's login</Button>
        {/if}
      </div>
    </Notice>
  {/if}
  {#if edit.ahead}
    <p role="status" class="rounded-box bg-accent-soft px-4 py-2">
      The repository has another version than {machine}. This is the one from the repository.
    </p>
  {/if}

  {#if edit.failure}
    <div role="alert">
      <Notice tone="bad" title="Can't {verb.toLowerCase()} the file">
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
        <p class="mt-1">{HARM[what]}, so this can't be saved.</p>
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
      <p>You can still {verb.toLowerCase()} it unchecked.</p>
    </Notice>
  {/if}
  {#if reviewing && edit.inGit}
    {#if also}<p class="font-medium">{also}</p>{/if}
    <MessageField
      bind:value={edit.message}
      hint="{machine} gets the commit right away{also ? ', and so do the others' : ''}."
    />
  {/if}

  <!-- Clipped rather than hidden, so that its header can stick. -->
  <div class="overflow-clip rounded-box border border-accent bg-surface">
    <div
      bind:this={header}
      class={["sticky top-0 z-10", what !== "default" && "mid:-top-4", "border-b border-accent bg-accent-soft px-4 py-2 text-label"]}
    >
      <div class="flex flex-wrap items-center justify-between gap-x-4 gap-y-2">
        <div class="min-w-0">
          <h3 bind:this={title} tabindex="-1" class="font-bold outline-none">
            {reviewing ? (edit.isNew ? "Review" : "Review changes") : edit.isNew ? "New file" : "Editing"}
          </h3>
          <p><Path {path} /></p>
        </div>
        <div class="flex flex-wrap gap-2 text-body">
          {#if asking}
            <Button onclick={() => (asking = false)}>Keep editing</Button>
            <Button onclick={() => edit.close()}>Discard changes</Button>
          {:else if reviewing}
            <Button onclick={() => edit.back()} disabled={edit.saving}>Back</Button>
            <!-- A mistake in defaults can cost every container its service. -->
            <Button
              look={(doubtful ? what === "default" : then && !edit.inGit) ? "normal" : "main"}
              onclick={() => finish(false)}
              busy={edit.saving && !both}
              disabled={!ready || (edit.saving && both)}
            >
              {edit.saving && !both ? doing : doubtful ? `${verb} anyway` : follows ? `${verb} and ${follows}` : verb}
            </Button>
            {#if then && !doubtful && !edit.inGit}
              <Button
                look="main"
                onclick={() => finish(true)}
                busy={edit.saving && both}
                disabled={!ready || (edit.saving && !both)}
              >
                {edit.saving && both ? doing : `${verb} and ${then}`}
              </Button>
            {/if}
          {:else}
            <Button onclick={cancel}>Cancel</Button>
            <Button look="main" onclick={() => edit.review()} disabled={!edit.reviewable}>
              {edit.isNew ? "Review" : "Review changes"}
            </Button>
          {/if}
        </div>
      </div>
      <!-- Here, as the end of a long file is out of sight. -->
      <div role="status" class="mt-1">
        <p>
          {summary(lines)}{#if !edit.checked && edit.reviewable}<span class="text-muted">. {what === "env" ? "Checking…" : "Checking with podman…"}</span>{:else if edit.looking && reviewing}<span class="text-muted">. Asking the repository…</span>{/if}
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
