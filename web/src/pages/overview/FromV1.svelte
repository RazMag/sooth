<script lang="ts">
  import { untrack } from "svelte";
  import { leftFromV1, Problem } from "../../api/client.ts";
  import type { FromV1, Machine } from "../../api/types.ts";
  import { machineHref, unitHref } from "../../router.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { nameOf, plural } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Notice from "../../ui/Notice.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import { review } from "../resources/answers.ts";

  let { online }: { online: Machine[] } = $props();

  const GUIDE = "https://github.com/RazMag/sooth/blob/main/docs/upgrading-to-v2.md";

  /** By machine. It's looked at once: what is done about it leads to other pages. */
  let found = $state.raw<Record<string, FromV1 | Error>>({});
  const asked = new Set<string>();
  const ids = $derived(online.map(({ id }) => id).join("\n"));
  $effect(() => {
    void ids;
    untrack(() => {
      for (const { id } of online) if (!asked.has(id)) void look(id);
    });
  });
  async function look(id: string) {
    asked.add(id);
    let left: FromV1 | Error;
    try {
      left = await leftFromV1(id);
    } catch (e) {
      // It has only just gone away. The page says so, and it's asked when it's back.
      if (e instanceof Problem && (e.code === "offline" || e.code === "noAnswer")) return void asked.delete(id);
      left = e as Error;
    }
    found = { ...found, [id]: left };
  }

  const all = $derived(online.flatMap(({ id }) => (found[id] ? [{ id, left: found[id] }] : [])));
  const failed = $derived(all.flatMap(({ id, left }) => (left instanceof Error ? [{ id, error: left }] : [])));
  const syncs = $derived(all.flatMap(({ id, left }) => (left instanceof Error ? [] : left.syncs.map((sync) => ({ id, ...sync })))));
  const ports = $derived(all.flatMap(({ id, left }) => (left instanceof Error ? [] : left.ports.map((port) => ({ id, ...port })))));
  const on = (id: string) => (machines.all.length > 1 ? ` on ${id}` : "");

  let asking = $state<string>();
  let problem = $state.raw<Error>();
  async function say(machine: string, file: string, port: string) {
    asking = `${machine}/${file}/${port}`;
    problem = undefined;
    try {
      await review({ machine, file }, port, true);
    } catch (e) {
      problem = e as Error;
    }
    asking = undefined;
  }
</script>

{#snippet guide(part: string, about: string)}
  <a href="{GUIDE}#{part}" target="_blank" rel="noreferrer" class="flex min-h-11 items-center self-start font-medium underline mid:min-h-7">
    What to do about {about}<span class="sr-only">, in a new tab</span>
  </a>
{/snippet}

<!-- What sooth 1 did and nothing does now, until someone sets it up again. -->
{#each failed as { id, error } (id)}
  <Notice tone="warn" title="Can't tell what sooth 1 has left{on(id)}"><ErrorText text={error.message} /></Notice>
{/each}
{#if syncs.length > 0}
  <Notice tone="warn" title="{plural(syncs.length, "folder")} no longer updated from git">
    <p class="max-w-150">Sooth 1 did that. This version doesn't, until you set it up again. The containers go on as they are.</p>
    <ul class="mt-1">
      {#each syncs as { id, folder, remote } (`${id}/${folder}`)}
        <li>
          <a href={machineHref(id, "syncs")} class="flex min-h-11 items-center hover:underline mid:min-h-7">
            <span class="wrap-anywhere">{folder}{on(id)}, from {remote}</span>
          </a>
        </li>
      {/each}
    </ul>
    {@render guide("git-syncs", "git syncs")}
  </Notice>
{/if}
{#if ports.length > 0}
  <Notice tone="warn" title="{plural(ports.length, "port")} that sooth 1 knew and this version doesn't">
    <p class="max-w-150">
      You told sooth 1 that these containers answer on them. This version has that in the quadlets, as
      <code>ExposeHostPort=</code>. It's only for you to see: nothing about how the containers run changes.
    </p>
    <ul class="mt-1">
      {#each ports as { id, file, port } (`${id}/${file}/${port}`)}
        {const key = $derived(`${id}/${file}/${port}`)}
        <li class="flex flex-wrap items-center justify-between gap-x-4 gap-y-1 py-1">
          <a href={unitHref({ machine: id, file })} class="flex min-h-11 items-center hover:underline mid:min-h-7">
            <span class="wrap-anywhere">{nameOf(file)}{on(id)}: {port}</span>
          </a>
          <Button busy={asking === key} disabled={asking !== undefined && asking !== key} onclick={() => say(id, file, port)}>
            {asking === key ? "Looking…" : "Review change"}<span class="sr-only"> for {nameOf(file)}, {port}</span>
          </Button>
        </li>
      {/each}
    </ul>
    {@render guide("ports", "ports")}
  </Notice>
{/if}
{#if problem}<ProblemNotice title="Can't change that" {problem} />{/if}
