<script lang="ts">
  import { Problem } from "../../api/client.ts";
  import { session } from "../../state/session.svelte.ts";
  import { theme } from "../../state/theme.svelte.ts";
  import Button from "../../ui/Button.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Segmented from "../../ui/Segmented.svelte";

  let busy = $state(false);
  let error = $state("");

  async function logOut() {
    busy = true;
    error = "";
    try {
      await session.end();
    } catch (e) {
      error = e instanceof Problem ? e.message : "Something went wrong. Try again.";
    } finally {
      busy = false;
    }
  }
</script>

<div class="mx-auto max-w-220">
  <h1>Settings</h1>
  <section class="mt-5 rounded-box border border-line-strong bg-surface p-5">
    <h2>This browser</h2>
    <div class="mt-4 flex flex-wrap items-center justify-between gap-3">
      <div>
        <p class="font-medium">Theme</p>
        <p class="text-label text-muted">System follows your device.</p>
      </div>
      <Segmented
        label="Theme"
        options={[
          { value: "system", label: "System" },
          { value: "light", label: "Light" },
          { value: "dark", label: "Dark" },
        ]}
        bind:value={theme.current}
      />
    </div>
    <div class="mt-4 flex flex-wrap items-center justify-between gap-3 border-t border-line pt-4">
      <div>
        <p class="font-medium">Log out</p>
        <p class="text-label text-muted">Other browsers stay logged in.</p>
      </div>
      <Button onclick={logOut} {busy}>Log out</Button>
    </div>
    {#if error}
      <div class="mt-4" role="alert"><Notice tone="bad" title="Couldn't log out">{error}</Notice></div>
    {/if}
  </section>
</div>
