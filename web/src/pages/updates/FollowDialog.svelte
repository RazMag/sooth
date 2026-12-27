<script lang="ts">
  import { checkSeries } from "../../api/client.ts";
  import type { Machine, Series, SeriesCheck, Unit } from "../../api/types.ts";
  import { nameOf } from "../../status.ts";
  import { shortImage } from "../../updates.ts";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Segmented from "../../ui/Segmented.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import { review } from "./review.ts";

  let { machine, unit, follow, close }: { machine: Machine; unit: Unit; follow: Series[]; close: () => void } = $props();

  // The page goes on meanwhile, but what is chosen here stays.
  // svelte-ignore state_referenced_locally
  let tag = $state(follow[0]!.tag);
  const image = $derived(shortImage(unit.runs!));
  const { newest } = $derived(follow.find((one) => one.tag === tag)!);
  /** The tag is in another file, which other containers can use too. */
  const elsewhere = $derived(unit.imageFrom !== unit.file ? unit.imageFrom! : undefined);
  const sharing = $derived(elsewhere ? machine.units.filter((one) => one !== unit && one.imageFrom === elsewhere && one.file !== elsewhere) : []);
  let auto = $state(true);

  // Some projects have a short tag that they never touch again.
  let checked = $state.raw<Record<string, SeriesCheck | Error>>({});
  $effect(() => {
    const asked = tag;
    checkSeries(machine.id, unit.file, asked).then(
      (found) => (checked = { ...checked, [asked]: found }),
      (problem: Error) => (checked = { ...checked, [asked]: problem }),
    );
  });
  const found = $derived(checked[tag]);

  let busy = $state(false);
  let problem = $state.raw<Error>();
  async function submit() {
    [busy, problem] = [true, undefined];
    try {
      await review({ machine: machine.id, file: unit.file }, { tag, auto: !elsewhere && !unit.autoUpdate && auto ? true : null, wait: false });
      close();
    } catch (e) {
      problem = e as Error;
    }
    busy = false;
  }
</script>

<Dialog title="Follow a series with {nameOf(unit.file)}" {close} {busy}>
  {#if follow.length > 1}
    <div><Segmented label="Tag" options={follow.map((one) => ({ value: one.tag, label: one.tag }))} bind:value={tag} /></div>
  {/if}
  <p>
    It runs <strong>{image.name} {image.tag}</strong> now. With the tag <strong>{tag}</strong> it gets
    {newest === image.tag ? "each new version of that series" : `${newest}, and each new version of that series after it`}.
  </p>
  <div role="status">
    {#if !found}
      <p class="text-muted">Checking whether {tag} is kept up to date…</p>
    {:else if found instanceof Error}
      <Notice tone="warn" title="Can't check whether {tag} is kept up to date"><ErrorText text={found.message} /></Notice>
    {:else if found.same}
      <p>{tag} is kept up to date: it's the same image as {found.newest}, the newest of them.</p>
    {:else}
      <Notice tone="warn" title="{tag} may not be kept up to date">
        <p>It isn't the same image as {found.newest}, the newest version it should cover. Look at what the project says about its tags first.</p>
      </Notice>
    {/if}
  </div>
  {#if elsewhere}
    <p>
      The tag is in {elsewhere}, so that file changes{#if sharing.length > 0}, also for {sharing.map(({ file }) => nameOf(file)).join(", ")}{/if}.
      {#if !unit.autoUpdate}Turn on updates here afterwards.{/if}
    </p>
  {:else if !unit.autoUpdate}
    <label class="flex min-h-11 cursor-pointer items-center gap-3 mid:min-h-7">
      <input type="checkbox" bind:checked={auto} class="size-4 cursor-[inherit] accent-accent-fill" />
      Let podman update it by itself
    </label>
  {/if}
  {#if problem}<ProblemNotice title="Can't change that" {problem} />{/if}

  {#snippet buttons()}
    <Button onclick={close} disabled={busy}>Cancel</Button>
    <Button look="main" onclick={submit} {busy}>{busy ? "Looking…" : "Review change"}</Button>
  {/snippet}
</Dialog>
