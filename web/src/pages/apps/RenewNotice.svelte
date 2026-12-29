<script lang="ts">
  import { isOver, RENEW } from "../../renew.ts";
  import type { UnitAddress } from "../../router.svelte.ts";
  import { renewing } from "../../state/renewing.svelte.ts";
  import { nameOf } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Dismiss from "../../ui/Dismiss.svelte";
  import ProblemNotice from "./ProblemNotice.svelte";

  let { address }: { address: UnitAddress } = $props();

  const one = $derived(renewing.of(address));
  const name = $derived(nameOf(address.file));
</script>

{#if one?.problem}
  <ProblemNotice
    title={one.step === "restarting" ? `${name} didn't start with its new image` : `Can't update ${name}`}
    problem={one.problem}
  />
  <div class="mt-2"><Button onclick={() => renewing.dismiss(address)}>Dismiss</Button></div>
{:else if one}
  <div role="status" class="flex items-center justify-between gap-3 rounded-box bg-accent-soft px-4 py-2">
    <p>{one.step ? RENEW[one.step] : "Waiting for another one on this machine…"}</p>
    {#if isOver(one.step)}<Dismiss act={() => renewing.dismiss(address)} />{/if}
  </div>
{/if}
