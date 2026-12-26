<script lang="ts">
  import { Problem, unitDetails } from "../../api/client.ts";
  import type { Unit, UnitDetails } from "../../api/types.ts";
  import { highlight } from "../../highlight.ts";
  import Button from "../../ui/Button.svelte";
  import CodeBox from "../../ui/CodeBox.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Notice from "../../ui/Notice.svelte";

  let { machine, unit }: { machine: string; unit: Unit } = $props();

  let details = $state.raw<UnitDetails>();
  let failed = $state.raw<Error>();
  let attempt = $state(0);

  // The event stream has no text, but it replaces the unit when that changes.
  $effect(() => {
    void attempt;
    let current = true;
    unitDetails(machine, unit.file).then(
      (found) => {
        if (current) [details, failed] = [found, undefined];
      },
      (problem: Error) => {
        if (current) failed = problem;
      },
    );
    return () => (current = false);
  });

  const wrong = $derived(details?.problems.map((p) => p.line) ?? []);
</script>

<div class="flex flex-col gap-4">
  {#if failed}
    <Notice tone="bad" title="Can't show the file">
      {#if failed instanceof Problem && failed.code === "noAnswer"}
        <!-- Our own words: there was nobody to say it. -->
        <p>{failed.message}</p>
      {:else}
        <ErrorText text={failed.message} />
      {/if}
      <div class="mt-2"><Button onclick={() => attempt++}>Try again</Button></div>
    </Notice>
  {/if}
  {#if details}
    {#if details.problems.length > 0}
      <Notice tone="bad" title="Podman can't read this file">
        <ul>
          {#each details.problems as problem (problem.line)}
            <li>Line {problem.line}: {problem.message}</li>
          {/each}
        </ul>
        <p>Until this is fixed, podman ignores every quadlet in the same folder.</p>
      </Notice>
    {/if}
    <CodeBox
      name={unit.folder ? `${unit.folder}/${unit.file}` : unit.file}
      lines={highlight(details.text)}
      {wrong}
    />
  {/if}
</div>
