<script lang="ts">
  import { logIn, Problem } from "../../api/client.ts";
  import { session } from "../../state/session.svelte.ts";
  import Button from "../../ui/Button.svelte";
  import Logo from "../../ui/Logo.svelte";

  let password = $state("");
  let busy = $state(false);
  let error = $state("");
  let field: HTMLInputElement;

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    busy = true;
    error = "";
    try {
      await logIn(password);
      session.begin();
    } catch (e) {
      error = messageFor(e);
      field.select();
    } finally {
      busy = false;
    }
  }

  function messageFor(e: unknown): string {
    if (!(e instanceof Problem)) return "Something went wrong. Try again.";
    if (e.code === "wrongPassword") return "That isn't the password. Try again.";
    return e.message;
  }
</script>

<main class="mx-auto flex min-h-dvh max-w-90 flex-col justify-center px-4 pb-24">
  <Logo />
  <h1 class="mt-1">Log in</h1>
  <form onsubmit={submit} class="mt-5 flex flex-col gap-4">
    <div>
      <label for="password" class="text-label font-medium">Password</label>
      <!-- svelte-ignore a11y_autofocus (the only thing to do here) -->
      <input
        bind:this={field}
        bind:value={password}
        id="password"
        type="password"
        autocomplete="current-password"
        required
        autofocus
        aria-invalid={error !== ""}
        aria-describedby="error"
        class="mt-1 h-11 w-full rounded-box border border-line-field bg-surface px-3 mid:h-9.5"
      />
      <p id="error" role="alert" class="mt-1 text-label text-bad">{error}</p>
    </div>
    <Button type="submit" look="main" {busy}>{busy ? "Logging in…" : "Log in"}</Button>
  </form>
</main>
