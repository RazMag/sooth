<script lang="ts">
  import { setAuthor } from "../../api/client.ts";
  import type { Author } from "../../api/types.ts";
  import Button from "../../ui/Button.svelte";
  import Field from "../../ui/Field.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import Section from "./Section.svelte";

  interface Props {
    author: Author;
    /** Whether it's sooth's own setting. */
    own: boolean;
    reread: () => Promise<void>;
  }
  let { author, own, reread }: Props = $props();

  // Whoever types isn't interrupted: it's made anew once it was saved.
  // svelte-ignore state_referenced_locally
  let [name, email] = $state([author.name, author.email]);
  let busy = $state<"save" | "reset">();
  let problem = $state.raw<Error>();
  const same = $derived(name.trim() === author.name && email.trim() === author.email);

  async function set(what: "save" | "reset") {
    if (busy) return;
    [busy, problem] = [what, undefined];
    try {
      await setAuthor(what === "save" ? { name, email } : null);
      await reread();
    } catch (e) {
      problem = e as Error;
    }
    busy = undefined;
  }
</script>

<Section title="Commits" text="Changes to folders that come from git are commits. This is who they are from.">
  <form
    onsubmit={(event) => {
      event.preventDefault();
      void set("save");
    }}
    class="flex max-w-90 flex-col gap-4"
  >
    <Field label="Name">
      {#snippet children(rest)}<input autocomplete="name" required bind:value={name} {...rest} />{/snippet}
    </Field>
    <Field label="Email" hint={own ? undefined : "Both come from git's settings on the machine that sooth runs on, or are made up if it has none."}>
      {#snippet children(rest)}<input autocomplete="email" autocapitalize="off" spellcheck={false} required bind:value={email} {...rest} />{/snippet}
    </Field>
    <div class="flex flex-wrap gap-2">
      <Button type="submit" busy={busy === "save"} disabled={same || !name.trim() || !email.trim()}>{busy === "save" ? "Saving…" : "Save"}</Button>
      {#if own}<Button busy={busy === "reset"} onclick={() => set("reset")}>Use git's settings</Button>{/if}
    </div>
    {#if problem}<ProblemNotice title="Can't change it" {problem} />{/if}
  </form>
</Section>
