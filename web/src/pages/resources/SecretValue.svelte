<script lang="ts">
  import { secretValue } from "../../api/client.ts";
  import Button from "../../ui/Button.svelte";
  import Command from "../../ui/Command.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";

  let { machine, name, old }: { machine: string; name: string; old: boolean } = $props();

  /** Only here, and only until this is closed. */
  let value = $state<string>();
  let doing = $state<"show" | "copy">();
  let said = $state("");
  let problem = $state.raw<Error>();

  // Browsers let a page copy only over https, or on the machine itself.
  const canCopy = isSecureContext && "clipboard" in navigator;

  async function ask(what: "show" | "copy") {
    doing = what;
    said = "";
    problem = undefined;
    try {
      if (what === "show") value = await secretValue(machine, name);
      else {
        // Begun at once: some browsers forget the press while they wait.
        const text = secretValue(machine, name).then((value) => new Blob([value], { type: "text/plain" }));
        text.catch((e: Error) => (problem = e));
        await navigator.clipboard.write([new ClipboardItem({ "text/plain": text })]);
        said = "Copied";
      }
    } catch (e) {
      problem ??= e as Error;
    }
    doing = undefined;
  }
</script>

<div>
  <h3 class="text-label font-medium text-muted">Value</h3>
  {#if value !== undefined}
    <div class="mt-1 whitespace-pre-wrap" data-secret><Command text={value} /></div>
  {/if}
  <div class="mt-1 flex flex-wrap items-center gap-2">
    {#if value === undefined}
      <Button onclick={() => ask("show")} disabled={old} busy={doing === "show"}>{doing === "show" ? "Asking…" : "Show"}</Button>
    {:else}
      <Button onclick={() => (value = undefined)}>Hide</Button>
    {/if}
    {#if canCopy}
      <Button onclick={() => ask("copy")} disabled={old} busy={doing === "copy"}>{doing === "copy" ? "Copying…" : "Copy"}</Button>
    {/if}
    <span role="status" class="text-muted">{said}</span>
  </div>
  {#if problem}<div class="mt-3"><ProblemNotice title="Can't get the value" {problem} /></div>{/if}
</div>
