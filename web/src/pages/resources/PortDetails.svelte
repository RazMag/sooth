<script lang="ts">
  import type { Port, Unit } from "../../api/types.ts";
  import { names, type Opened, openOn, type Resource } from "../../resources.ts";
  import { unitHref } from "../../router.svelte.ts";
  import { statusOf } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Facts from "../../ui/Facts.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Status from "../../ui/Status.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import { review } from "./answers.ts";

  let { resource, opened, old }: { resource: Resource; opened: Opened[]; old: boolean } = $props();

  const { machine } = $derived(resource);
  const rivals = $derived([
    ...new Set([...opened.map(({ unit }) => unit.file), ...opened.flatMap(({ port }) => port.clashes)]),
  ].flatMap((file) => machine.units.find((unit) => unit.file === file) ?? []));
  const others = $derived(rivals.filter((rival) => !opened.some(({ unit }) => unit === rival)));
  const facts = $derived([
    { label: "Machine", value: machine.id },
    { label: "Open on", value: [...new Set(opened.map(({ port }) => openOn(port)))].join(", ") },
  ]);

  let asking = $state<string>();
  let problem = $state.raw<Error>();
  async function say(unit: Unit, port: Port, answers: boolean) {
    asking = unit.file;
    problem = undefined;
    try {
      await review({ machine: machine.id, file: unit.file }, `${port.container}/${port.protocol}`, answers);
    } catch (e) {
      problem = e as Error;
    }
    asking = undefined;
  }

  const range = (port: Port) => (port.container.includes("-") ? "ports" : "port");
</script>

{#snippet row(unit: Unit)}
  <a
    href={unitHref({ machine: machine.id, file: unit.file })}
    class="flex min-h-11 min-w-0 flex-1 items-center justify-between gap-4 -outline-offset-2 hover:underline mid:min-h-9.5"
  >
    <span class="min-w-0 truncate font-medium" title={unit.file}>{unit.file}</span>
    <Status {...statusOf(unit.state, unit.kind)} {old} />
  </a>
{/snippet}

{#if resource.problem}
  <Notice tone="warn" title="{names(rivals)} want the same port">
    <p>
      The first one to start gets it, and the {rivals.length > 2 ? "others fail" : "other one fails"}. Give one of them
      another port: in <code>PublishPort=</code> that's the number before the colon.
    </p>
  </Notice>
{/if}
<Facts {facts} />
{#if problem}<ProblemNotice title="Can't change that" {problem} />{/if}
<section class="flex flex-col gap-3">
  <h3 class="text-label font-medium text-muted">Opened by</h3>
  <!-- One quadlet can open it on two addresses. -->
  {#each opened as { unit, port }, i (i)}
    {const members = $derived(machine.units.filter(({ pod }) => pod === unit.file))}
    {const said = $derived(port.answering.some(({ declared }) => declared))}
    <div class="rounded-box border border-line-strong bg-surface px-4 py-1">
      {@render row(unit)}
      <p class="pb-2 text-label text-muted">
        {#if port.hostNetwork}
          It shares the machine's network, and its quadlet says that it uses this port.
        {:else}
          It leads to {range(port)} {port.container} in the {unit.kind === "container" ? "container" : "pod"}.
        {/if}
        {#if port.host === null}Podman picks another port of the machine at each start.{/if}
        {#if port.address && opened.length > 1}Open only on {port.address}.{/if}
      </p>
      {#if members.length > 0}
        <div class="border-t border-line py-2">
          <h4 class="text-label font-medium text-muted">Who answers in the pod</h4>
          {#if port.answering.length === 0}
            <p>Nobody says so: neither a quadlet nor an image that is there.</p>
          {/if}
          <ul>
            {#each members as member (member.file)}
              {const answers = $derived(port.answering.find(({ file }) => file === member.file))}
              <li class="flex flex-wrap items-center justify-between gap-x-4 border-t border-line py-1 first:border-0">
                <div class="min-w-0 flex-1 basis-48">
                  <a
                    href={unitHref({ machine: machine.id, file: member.file })}
                    class="flex min-h-11 items-center truncate font-medium hover:underline mid:min-h-7"
                  >
                    {member.file}
                  </a>
                  {#if answers}
                    <p class="-mt-1 pb-1 text-label text-muted">
                      {answers.declared ? "Its quadlet says that it answers" : "Its image says that it answers"}
                    </p>
                  {/if}
                </div>
                <Button
                  onclick={() => say(member, port, !answers?.declared)}
                  disabled={old || (asking !== undefined && asking !== member.file)}
                  busy={asking === member.file}
                >
                  {answers?.declared ? "Not this one" : said ? "This one too" : "It's this one"}<span class="sr-only">: {member.file}</span>
                </Button>
              </li>
            {/each}
          </ul>
          <p class="mt-1 text-label text-muted">
            Sooth writes your choice into the container's quadlet, as <code>ExposeHostPort=</code>. Nothing about how it
            runs changes.
          </p>
        </div>
      {/if}
    </div>
  {/each}
</section>
{#if others.length > 0}
  <!-- Theirs has another name: a range that this one is part of, for example. -->
  <section>
    <h3 class="text-label font-medium text-muted">Also wanted by</h3>
    {#each others as unit (unit.file)}
      <div class="mt-1 rounded-box border border-line-strong bg-surface px-4">{@render row(unit)}</div>
    {/each}
  </section>
{/if}
