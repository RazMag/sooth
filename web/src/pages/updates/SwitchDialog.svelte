<script lang="ts">
  import { suggestUpdates } from "../../api/client.ts";
  import type { Machine, UpdateSuggestion } from "../../api/types.ts";
  import { diff } from "../../diff.ts";
  import { switching } from "../../state/switching.svelte.ts";
  import { nameOf, plural } from "../../status.ts";
  import { type Decision, described, type Outdated, shortImage } from "../../updates.ts";
  import Button from "../../ui/Button.svelte";
  import Dialog from "../../ui/Dialog.svelte";
  import Diff from "../../ui/Diff.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Select from "../../ui/Select.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";

  let { decision, online, close }: { decision: Decision; online: (machine: Machine) => boolean; close: () => void } = $props();

  // The page goes on meanwhile, but what is decided here stays.
  // svelte-ignore state_referenced_locally
  const { image, page, upgrades, containers } = decision;
  const { name } = shortImage(image);
  const keyOf = ({ machine, unit }: Outdated) => `${machine.id}/${unit.file}`;

  let tag = $state(upgrades[0]!.tag);
  const chosen = $derived(upgrades.find((one) => one.tag === tag)!);
  let without = $state.raw<string[]>([]);

  /** Why it can't be one of them. */
  function why(one: Outdated): string | undefined {
    if (!online(one.machine)) return `${one.machine.id} is offline`;
    if (switching.has(one.machine.id, one.unit.file)) return "it's being switched already";
    return one.upgrades.some((upgrade) => upgrade.tag === tag) ? undefined : `${tag} isn't newer than its ${shortImage(one.unit.runs!).tag}`;
  }
  const possible = $derived(containers.filter((one) => !why(one)));
  const ticked = $derived(possible.filter((one) => !without.includes(keyOf(one))));

  // What each file would be. Asked anew for each tag.
  let found = $state.raw<Record<string, UpdateSuggestion | Error>>({});
  const askedFor = (one: Outdated, tag: string) => `${keyOf(one)} ${tag}`;
  const wanted = $derived(JSON.stringify(possible.map((one) => askedFor(one, tag))));
  $effect(() => {
    const keys = JSON.parse(wanted) as string[];
    for (const one of containers) {
      const key = keys.find((key) => key.startsWith(`${keyOf(one)} `));
      if (!key) continue;
      const mine = key.slice(keyOf(one).length + 1);
      suggestUpdates(one.machine.id, one.unit.file, { tag: mine, auto: null, wait: false }).then(
        (suggestion) => (found = { ...found, [key]: suggestion }),
        (problem: Error) => (found = { ...found, [key]: problem }),
      );
    }
  });

  interface Change {
    /** Whoever was ticked first, if several have their tag in one `.image`. */
    one: Outdated;
    suggestion: UpdateSuggestion;
    /** All that get the new version with it. */
    users: string[];
  }
  const changes = $derived.by(() => {
    const files = new Map<string, Change>();
    for (const one of ticked) {
      const suggestion = found[askedFor(one, tag)];
      if (!suggestion || suggestion instanceof Error) continue;
      const key = `${one.machine.id}/${suggestion.file}`;
      const users = one.machine.units.filter(({ kind, imageFrom }) => kind === "container" && imageFrom === suggestion.file);
      if (!files.has(key)) files.set(key, { one, suggestion, users: users.map(({ file }) => nameOf(file)) });
    }
    return [...files.values()];
  });
  const loading = $derived(ticked.some((one) => !found[askedFor(one, tag)]));
  const total = $derived(changes.reduce((sum, { users }) => sum + users.length, 0));

  function toggle(one: Outdated, on: boolean) {
    without = on ? without.filter((key) => key !== keyOf(one)) : [...without, keyOf(one)];
  }

  function submit() {
    void switching.start(
      `${name} ${tag}`,
      changes.map(({ one, suggestion }) => ({ machine: one.machine.id, file: one.unit.file, tag, hash: suggestion.hash })),
    );
    close();
  }
</script>

<Dialog title="Switch {name} to {tag}" {close}>
  {#if upgrades.length > 1}
    <label class="flex flex-wrap items-center gap-3">
      <span class="font-medium">Version</span>
      <Select label="Version" options={upgrades.map((one) => ({ value: one.tag, label: described(one) }))} value={tag} change={(to) => (tag = to)} />
    </label>
  {/if}
  <p>
    {#if chosen.moves}
      {tag} is {chosen.newest} now, and moves on to each new version of that series.
    {:else}
      {tag} is one exact version, so it stays on that.
    {/if}
    {#if page}
      <a href={page.url} target="_blank" rel="noreferrer" class="underline">{page.releases ? "Release notes" : "About the image"}<span class="sr-only">, in a new tab</span></a>
    {/if}
  </p>
  <Notice tone="warn" title="Sooth makes no backup">
    <p>Some apps change their data when a new version starts, and then the old version can't read it any more. Make a copy of what matters first.</p>
  </Notice>

  <ul class="flex flex-col gap-3">
    {#each containers as one (keyOf(one))}
      {const reason = $derived(why(one))}
      {const suggestion = $derived(found[askedFor(one, tag)])}
      {const change = $derived(changes.find((change) => change.one === one))}
      {const with_ = $derived(changes.find((change) => change.one !== one && change.one.machine === one.machine && change.users.includes(nameOf(one.unit.file))))}
      <li>
        <label class={["flex min-h-11 items-center gap-3 mid:min-h-7", reason ? "text-muted" : "cursor-pointer"]}>
          <input
            type="checkbox"
            disabled={!!reason}
            bind:checked={() => ticked.includes(one), (on) => toggle(one, on)}
            class="size-4 shrink-0 cursor-[inherit] accent-accent-fill"
          />
          <span class="wrap-anywhere"><span class="font-medium">{nameOf(one.unit.file)}</span> on {one.machine.id}{#if reason}: {reason}{/if}</span>
        </label>
        {#if ticked.includes(one)}
          {#if suggestion instanceof Error}
            <ProblemNotice title="Can't switch this one" problem={suggestion} />
          {:else if change}
            <div class="mt-1 rounded-box border border-line">
              <p class="border-b border-line px-4 py-2 font-mono text-label text-muted wrap-anywhere">{change.suggestion.file}</p>
              <Diff lines={diff(change.suggestion.text, change.suggestion.suggested)} />
            </div>
            {#if change.users.length > 1}<p class="mt-1 text-label text-muted">This file has the tag for {change.users.join(", ")}.</p>{/if}
          {:else if with_}
            <p class="text-label text-muted">Its tag is in {with_.suggestion.file} too.</p>
          {:else}
            <p class="text-label text-muted">Loading…</p>
          {/if}
        {:else if with_}
          <p class="text-label text-muted">It gets the new version all the same, because its tag is in {with_.suggestion.file} too.</p>
        {/if}
      </li>
    {/each}
  </ul>
  <p class="text-label text-muted">
    Sooth downloads the image first. If that doesn't work, nothing changes. Then it saves the change and restarts what is running. If the new
    version doesn't start, it stays as it is, and nothing goes back by itself.
  </p>

  {#snippet buttons()}
    <Button onclick={close}>Cancel</Button>
    <Button look="main" onclick={submit} disabled={changes.length === 0} busy={loading}>
      Switch {total > 1 ? plural(total, "container") : ""}
    </Button>
  {/snippet}
</Dialog>
