<script lang="ts">
  import { unitDetails, unitHistory } from "../../api/client.ts";
  import type { GitChange, Unit } from "../../api/types.ts";
  import { diff, summary } from "../../diff.ts";
  import { router, type UnitAddress } from "../../router.svelte.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import { edit } from "../../state/edit.svelte.ts";
  import { ago } from "../../status.ts";
  import { short } from "../../syncs.ts";
  import Button from "../../ui/Button.svelte";
  import Diff from "../../ui/Diff.svelte";
  import { filters } from "./filters.svelte.ts";
  import LoadProblem from "./LoadProblem.svelte";
  import ProblemNotice from "./ProblemNotice.svelte";

  interface Props {
    address: UnitAddress;
    unit: Unit;
    /** Whether the machine can be asked. */
    online: boolean;
  }
  let { address, unit, online }: Props = $props();

  /** The server gives no more. */
  const MOST = 50;

  let changes = $state.raw<GitChange[]>();
  let failed = $state.raw<Error>();
  let attempt = $state(0);
  let open = $state<string>();
  let busy = $state<string>();
  let problem = $state.raw<Error>();

  // The unit is replaced when its file changes: then there is a new commit.
  $effect(() => {
    void [attempt, unit];
    let current = true;
    unitHistory(address.machine, address.file).then(
      (found) => {
        if (current) [changes, failed] = [found, undefined];
      },
      (e: Error) => {
        if (current) failed = e;
      },
    );
    return () => (current = false);
  });

  /** Opens it for review, like any other edit. */
  async function goBack({ id, after }: GitChange) {
    if (busy || after === null) return;
    [busy, problem] = [id, undefined];
    try {
      const { text, hash } = await unitDetails(address.machine, address.file);
      edit.suggest(address, { text, hash, suggested: after }, { harmless: false, message: `Go back to ${address.file} of ${short(id)}` });
      router.go(filters.unit(address, { full: router.query.get("full") === "1" }));
    } catch (e) {
      problem = e as Error;
    }
    busy = undefined;
  }
</script>

<div class="flex flex-col gap-4">
  {#if failed}<LoadProblem title="Can't show the history" problem={failed} again={() => attempt++} />{/if}
  {#if problem}<ProblemNotice title="Can't open that version" {problem} />{/if}
  {#if !changes}
    {#if !failed}<p class="text-muted">Asking the repository…</p>{/if}
  {:else if changes.length === 0}
    <p>No commit has this file. It's only on {address.machine}.</p>
  {:else}
    <ul class="overflow-clip rounded-box border border-line-strong bg-surface">
      {#each changes as change, i (change.id)}
        {const isOpen = $derived(open === change.id)}
        {const lines = $derived(isOpen ? diff(change.before ?? "", change.after ?? "") : [])}
        <li class={i > 0 ? "border-t border-line" : undefined}>
          <button
            type="button"
            class="block w-full px-4 py-2 text-left hover:bg-raised"
            aria-expanded={isOpen}
            onclick={() => (open = isOpen ? undefined : change.id)}
          >
            <span class="block font-medium wrap-anywhere">{change.subject}</span>
            <span class="block text-label text-muted wrap-anywhere">
              <span class="font-mono">{short(change.id)}</span> · {change.author} · {ago(change.time, clock.now)}{change.there === false ? ` · not on ${address.machine} yet` : ""}
            </span>
          </button>
          {#if isOpen}
            <div class="border-t border-line">
              <div class="flex flex-wrap items-center justify-between gap-2 px-4 py-2">
                <p class="text-label text-muted">
                  {change.before === null ? "Added" : change.after === null ? "Deleted" : summary(lines)}
                </p>
                {#if change.after !== null && change.after !== changes[0]!.after}
                  <Button onclick={() => goBack(change)} busy={busy === change.id} disabled={!online || edit.at !== undefined}>
                    Go back to this version
                  </Button>
                {/if}
              </div>
              <Diff {lines} />
            </div>
          {/if}
        </li>
      {/each}
    </ul>
    {#if changes.length === MOST}<p class="text-label text-muted">Only the last {MOST} are shown.</p>{/if}
  {/if}
</div>
