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
  import Select from "../../ui/Select.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import SharedHint from "../apps/SharedHint.svelte";
  import { syncedFolder } from "../../syncs.ts";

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
  /** The path of its file, if that comes from git. */
  function inGit({ one: { machine }, suggestion }: Change): string | undefined {
    const folder = machine.units.find(({ file }) => file === suggestion.file)?.folder ?? "";
    return syncedFolder(machine, folder) === undefined ? undefined : `${folder}/${suggestion.file}`;
  }
  /** The machines where the same file is ticked. */
  const along = ({ suggestion }: Change) => changes.filter((one) => one.suggestion.file === suggestion.file).map(({ one }) => one.machine.id);
  const loading = $derived(ticked.some((one) => !found[askedFor(one, tag)]));
  const total = $derived(changes.reduce((sum, { users }) => sum + users.length, 0));

  /** Those not to back up. */
  let unsaved = $state.raw<string[]>([]);
  /** What the containers have in volumes that are there. */
  const volumesOf = ({ one: { machine }, users }: Change): string[] => {
    const own = machine.units.filter(({ kind, file }) => kind === "container" && users.includes(nameOf(file)));
    // Those of its pod are also its own.
    const pods = machine.units.filter(({ file }) => own.some(({ pod }) => pod === file));
    const there = new Set(machine.supplies?.volumes.map(({ name }) => name));
    return [...new Set([...own, ...pods].flatMap(({ volumes }) => volumes))].filter((name) => there.has(name));
  };
  const volumes = $derived(
    [...Map.groupBy(changes.flatMap((change) => volumesOf(change).map((name) => ({ machine: change.one.machine.id, name, by: change.users }))), ({ machine, name }) => `${machine}/${name}`).values()].map(
      (same) => ({ ...same[0]!, by: [...new Set(same.flatMap(({ by }) => by))] }),
    ),
  );

  function toggle(one: Outdated, on: boolean) {
    without = on ? without.filter((key) => key !== keyOf(one)) : [...without, keyOf(one)];
  }

  function submit() {
    void switching.start(
      `${name} ${tag}`,
      changes.map((change) => {
        const { machine, unit } = change.one;
        const backup = volumesOf(change).filter((name) => !unsaved.includes(`${machine.id}/${name}`));
        return { machine: machine.id, file: unit.file, tag, hash: change.suggestion.hash, backup };
      }),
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
            {const path = $derived(inGit(change))}
            {#if path}
              <div class="mt-1">
                <SharedHint machine={one.machine.id} {path} done="switched" without={along(change)} more="Nothing is backed up there." />
              </div>
            {/if}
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
  <fieldset class="rounded-box border border-line-strong px-4 pt-2 pb-3">
    <legend class="px-1 font-medium">Back up first</legend>
    <p class="text-label text-muted">
      Some apps change their data when a new version starts, and then the old version can't read it any more. With a backup you can still go back.
    </p>
    {#each volumes as { machine, name: volume, by } (`${machine}/${volume}`)}
      <label class="flex min-h-11 cursor-pointer items-center gap-3 mid:min-h-8">
        <input
          type="checkbox"
          bind:checked={() => !unsaved.includes(`${machine}/${volume}`), (on) => (unsaved = on ? unsaved.filter((one) => one !== `${machine}/${volume}`) : [...unsaved, `${machine}/${volume}`])}
          class="size-4 shrink-0 cursor-[inherit] accent-accent-fill"
        />
        <span class="wrap-anywhere"><span class="font-medium">{volume}</span> of {by.join(", ")} on {machine}</span>
      </label>
    {:else}
      {#if changes.length > 0}<p class="mt-2">{total === 1 ? "It has" : "They have"} no volume to back up.</p>{/if}
    {/each}
    <p class="mt-1 text-label text-muted">
      {#if volumes.length > 0}What uses them is stopped while Sooth copies them.{/if}
      Folders of the machine that a container uses aren't backed up: copy those yourself.
    </p>
  </fieldset>
  <p class="text-label text-muted">
    Sooth downloads the image first. If that or the backup doesn't work, nothing changes. Then it saves the change and restarts what is running.
    If the new version doesn't start, the container stays down until you fix it or put the old tag back. Sooth doesn't go back by itself, because
    the new version may have changed the data already.
  </p>

  {#snippet buttons()}
    <Button onclick={close}>Cancel</Button>
    <Button look="main" onclick={submit} disabled={changes.length === 0} busy={loading}>
      Switch {total > 1 ? plural(total, "container") : ""}
    </Button>
  {/snippet}
</Dialog>
