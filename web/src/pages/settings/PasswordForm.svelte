<script lang="ts">
  import { Problem, setPassword } from "../../api/client.ts";
  import Button from "../../ui/Button.svelte";
  import Field from "../../ui/Field.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import Section from "./Section.svelte";

  const SHORTEST = 8;
  let [old, wanted, again] = $state(["", "", ""]);
  let busy = $state(false);
  let done = $state(false);
  let problem = $state.raw<Error>();
  let wrong = $derived(problem instanceof Problem && problem.code === "wrongPassword");
  const unlike = $derived(again !== "" && again !== wanted);

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    [busy, done, problem] = [true, false, undefined];
    try {
      await setPassword(old, wanted);
      [old, wanted, again] = ["", "", ""];
      done = true;
    } catch (e) {
      problem = e as Error;
    }
    busy = false;
  }
</script>

<Section title="Password" text="Everyone who uses sooth logs in with the same password. Changing it logs out all other browsers.">
  <form onsubmit={save} class="flex max-w-90 flex-col gap-4">
    <Field label="Current password">
      {#snippet children(rest)}<input type="password" autocomplete="current-password" required bind:value={old} {...rest} />{/snippet}
    </Field>
    <Field label="New password" hint="At least {SHORTEST} characters">
      {#snippet children(rest)}<input type="password" autocomplete="new-password" required minlength={SHORTEST} bind:value={wanted} {...rest} />{/snippet}
    </Field>
    <Field label="New password again">
      {#snippet children(rest)}<input type="password" autocomplete="new-password" required bind:value={again} aria-invalid={unlike} {...rest} />{/snippet}
    </Field>
    <div class="flex flex-wrap items-center gap-x-4 gap-y-2">
      <Button type="submit" {busy} disabled={!old || !wanted || again !== wanted}>{busy ? "Changing…" : "Change password"}</Button>
      <p role="status">{done ? "Changed. All other browsers are logged out." : unlike ? "The new ones aren't the same." : ""}</p>
    </div>
    {#if problem}
      <ProblemNotice title={wrong ? "The current password is wrong" : "Can't change the password"} {problem} />
    {/if}
  </form>
</Section>
