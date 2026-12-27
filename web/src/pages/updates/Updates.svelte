<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import type { Machine, Unit, WantedUpdates } from "../../api/types.ts";
  import { unitHref } from "../../router.svelte.ts";
  import { clock } from "../../state/clock.svelte.ts";
  import { machines } from "../../state/machines.svelte.ts";
  import { Updates } from "../../state/updates.svelte.ts";
  import { nameOf, plural } from "../../status.ts";
  import { type Decision, decisions, following, type Following, type Group, unwell, version, waiting } from "../../updates.ts";
  import Button from "../../ui/Button.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Status from "../../ui/Status.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import FollowDialog from "./FollowDialog.svelte";
  import MachineUpdates from "./MachineUpdates.svelte";
  import WaitDialog from "./WaitDialog.svelte";
  import Decisions from "./Decisions.svelte";
  import { review } from "./review.ts";
  import SwitchDialog from "./SwitchDialog.svelte";
  import Switching from "./Switching.svelte";

  const updates = new Updates();
  onDestroy(() => updates.stop());

  const online = ({ link }: Machine) => machines.link !== "lost" && link.state === "online";
  /** Which machines there are to ask, and which images to ask about. */
  const asked = $derived(JSON.stringify(machines.all.filter(online).map(({ id, units }) => [id, units.map(({ runs }) => runs)])));
  $effect(() => {
    void clock.now;
    if (document.hidden) return;
    const ids = (JSON.parse(asked) as [string, unknown][]).map(([id]) => id);
    untrack(() => ids.forEach((id) => void updates.load(id)));
  });

  interface Row extends Following {
    machine: Machine;
    unit: Unit;
  }
  const rows = $derived(
    machines.all.flatMap((machine): Row[] =>
      machine.units
        .filter(({ kind }) => kind === "container")
        .map((unit) => ({ machine, unit, ...following(unit, updates.all[machine.id]?.updates) })),
    ),
  );

  const GROUPS: { group: Group; title: string; text: string }[] = [
    {
      group: "stuck",
      title: "Stay on one version",
      text: "Their tag names one exact version, so they get no updates. There is a shorter tag that moves on to new ones.",
    },
    {
      group: "manual",
      title: "Could update by themselves",
      text: "Their tag moves on to new versions, but podman leaves these containers as they are until you turn that on.",
    },
    { group: "auto", title: "Update by themselves", text: "Podman restarts them when there is a new image for their tag. It leaves out what isn't running." },
    { group: "other", title: "Others", text: "Sooth has nothing to suggest for these." },
  ];

  const open = $derived(decisions(machines.all, (id) => updates.all[id]?.updates));
  let deciding = $state.raw<Decision>();
  let choosing = $state.raw<Row>();
  let waitingFor = $state.raw<Row>();
  let asking = $state<string>();
  let problem = $state.raw<{ at: string; error: Error }>();

  const keyOf = ({ machine, unit }: Row) => unitHref({ machine: machine.id, file: unit.file });
  async function change(row: Row, wanted: WantedUpdates) {
    if (asking) return;
    [asking, problem] = [keyOf(row), undefined];
    try {
      await review({ machine: row.machine.id, file: row.unit.file }, wanted);
    } catch (e) {
      problem = { at: keyOf(row), error: e as Error };
    }
    asking = undefined;
  }

  /** What podman has done or will do with it. */
  function status({ machine, unit }: Row) {
    const known = updates.all[machine.id]?.updates;
    if (!known) return undefined;
    const bad = unwell(machine, known).find((one) => one.unit === unit)?.done;
    if (bad) return bad === "failed" ? ({ word: "Failed", tone: "bad" } as const) : ({ word: "Went back", tone: "warn" } as const);
    return waiting(machine, known).some(({ file }) => file === unit.file) ? ({ word: "New image", tone: "ok" } as const) : undefined;
  }
</script>

<div class="mx-auto flex max-w-328 flex-col gap-8">
  <div>
    <h1>Updates</h1>
    <Switching over={(ids) => ids.forEach((id) => void updates.load(id))} />
    <Decisions all={open} {online} checking={(id) => !!updates.all[id]?.updates?.checking} choose={(decision) => (deciding = decision)} />
    <ul class="mt-4 grid gap-4 mid:grid-cols-2">
      {#each machines.all as machine (machine.id)}
        <MachineUpdates {machine} known={updates.all[machine.id]} old={!online(machine)} load={() => updates.load(machine.id)} />
      {/each}
    </ul>
  </div>

  {#each GROUPS as { group, title, text } (group)}
    {const mine = $derived(rows.filter((row) => row.group === group))}
    {#if mine.length > 0}
      <section aria-labelledby="group-{group}">
        <h2 id="group-{group}" class="text-heading font-bold">{title} <span class="font-normal text-muted">{mine.length}</span></h2>
        <p class="mt-1 max-w-150 text-muted">{text}</p>
        <ul class="mt-3 rounded-box border border-line-strong bg-surface">
          {#each mine as row (keyOf(row))}
            {const { machine, unit, follow, note } = $derived(row)}
            {const old = $derived(!online(machine))}
            {const now = $derived(status(row))}
            {const known = $derived(updates.all[machine.id]?.updates)}
            {const image = $derived(known?.images.find(({ file }) => file === unit.file))}
            {const running = $derived(version(unit, image, !!known?.checking))}
            <li class={["border-b border-line px-4 py-3 last:border-0", old && "text-muted"]}>
              <div class="flex flex-wrap items-center justify-between gap-x-6 gap-y-2">
                <div class="min-w-0 flex-1 basis-60">
                  <p class="flex flex-wrap items-baseline gap-x-2">
                    <a href={keyOf(row)} class="font-bold wrap-anywhere hover:underline">{nameOf(unit.file)}</a>
                    {#if machines.all.length > 1}<span class="text-label text-muted">{machine.id}</span>{/if}
                  </p>
                  {#if unit.runs}<p class="font-mono text-label text-muted wrap-anywhere">{unit.runs}{#if running}<span class="font-sans">{" · "}{running}</span>{/if}</p>{/if}
                </div>
                {#if now}<Status {...now} {old} />{/if}
                {#if group === "stuck"}
                  <Button disabled={old} onclick={() => (choosing = row)}>
                    Follow {follow.length === 1 ? follow[0]!.tag : "a series"}…<span class="sr-only"> for {nameOf(unit.file)}</span>
                  </Button>
                {:else if group === "manual" || group === "auto"}
                  <Button disabled={old} busy={asking === keyOf(row)} onclick={() => change(row, { tag: null, auto: group === "manual", wait: false })}>
                    {group === "manual" ? "Turn on" : "Turn off"}<span class="sr-only"> updates of {nameOf(unit.file)}</span>
                  </Button>
                {/if}
              </div>
              {#if old && !updates.all[machine.id]?.updates && group === "other"}
                <p class="mt-1 text-label text-muted">Sooth can't reach {machine.id}, so it can't tell more.</p>
              {:else if note}<p class="mt-1 max-w-150 text-label text-muted">{note}</p>{/if}
              {#if group === "auto" && image?.health === "none"}
                <p class="mt-1 max-w-150 text-label text-muted">
                  It has no health check, so podman doesn't notice if a new version starts but doesn't work. To change that, give its quadlet
                  a <span class="font-mono">HealthCmd=</span> that fits the app, and <span class="font-mono">Notify=healthy</span>.
                </p>
              {:else if group === "auto" && image?.health === "ignored"}
                <p class="mt-1 max-w-150 text-label text-muted">
                  It has a health check, but podman doesn't wait for it, so it keeps a new version that starts but doesn't work.
                  <button type="button" class="font-medium text-ink underline disabled:opacity-60" disabled={old} onclick={() => (waitingFor = row)}>
                    Wait for it…<span class="sr-only"> with {nameOf(unit.file)}</span>
                  </button>
                </p>
              {/if}
              {#if row.problem}<div class="mt-1 text-muted"><ErrorText text={row.problem} /></div>{/if}
              {#if problem?.at === keyOf(row)}
                <div class="mt-3"><ProblemNotice title="Can't change that" problem={problem.error} /></div>
              {/if}
            </li>
          {/each}
        </ul>
      </section>
    {/if}
  {/each}
  {#if machines.all.some(({ facts }) => facts) && rows.length === 0}
    <p class="text-muted">There are no containers so far.</p>
  {/if}
  <!-- Heard, not seen: the list fills by itself. -->
  <p class="sr-only" role="status">
    {#if rows.some(({ group }) => group === "stuck")}{plural(rows.filter(({ group }) => group === "stuck").length, "container")} could follow a series{/if}
  </p>
</div>

{#if choosing}
  <FollowDialog machine={choosing.machine} unit={choosing.unit} follow={choosing.follow} close={() => (choosing = undefined)} />
{/if}
{#if waitingFor}
  <WaitDialog machine={waitingFor.machine} unit={waitingFor.unit} close={() => (waitingFor = undefined)} />
{/if}
{#if deciding}
  <SwitchDialog decision={deciding} {online} close={() => (deciding = undefined)} />
{/if}
