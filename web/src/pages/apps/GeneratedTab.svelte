<script lang="ts">
  import { generatedService } from "../../api/client.ts";
  import type { Generated, Unit } from "../../api/types.ts";
  import { highlight } from "../../highlight.ts";
  import type { UnitAddress } from "../../router.svelte.ts";
  import CodeBox from "../../ui/CodeBox.svelte";
  import ErrorText from "../../ui/ErrorText.svelte";
  import Notice from "../../ui/Notice.svelte";
  import LoadProblem from "./LoadProblem.svelte";

  interface Props {
    address: UnitAddress;
    unit: Unit;
    /** Whether the machine can be asked. */
    online: boolean;
  }
  let { address, unit, online }: Props = $props();

  let service = $state.raw<Generated>();
  let failed = $state.raw<Error>();
  let attempt = $state(0);

  // The unit is replaced when its file changes, and then podman makes another one.
  $effect(() => {
    void attempt;
    if (!online) return;
    let current = true;
    generatedService(address.machine, unit.file).then(
      (found) => {
        if (current) [service, failed] = [found, undefined];
      },
      (problem: Error) => {
        if (current) failed = problem;
      },
    );
    return () => (current = false);
  });
</script>

<div class="flex flex-col gap-4">
  {#if failed}
    <LoadProblem title="Can't show the service" problem={failed} again={() => attempt++} />
  {/if}
  {#if service?.text != null}
    <p class="text-muted">This is the service that podman makes of the quadlet, and what systemd runs. To change it, edit the quadlet.</p>
    <CodeBox name={unit.service} lines={highlight(service.text)} />
  {:else if service}
    <Notice tone="bad" title="There is no service">
      {#if service.said.length > 0}
        <p>Podman made none of this quadlet. It says:</p>
        {#each service.said as text}<div class="mt-1"><ErrorText {text} /></div>{/each}
      {:else}
        <p>Podman has nothing to say about it. If the quadlet is new, systemd may not have read it yet.</p>
      {/if}
    </Notice>
  {:else if !online}
    <p class="text-muted">Sooth can't reach {address.machine}, so it can't show the service.</p>
  {/if}
</div>
