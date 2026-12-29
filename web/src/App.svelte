<script lang="ts">
  import Jump from "./jump/Jump.svelte";
  import { PAGES } from "./pages.ts";
  import Apps from "./pages/apps/Apps.svelte";
  import Login from "./pages/login/Login.svelte";
  import Machines from "./pages/machines/Machines.svelte";
  import Overview from "./pages/overview/Overview.svelte";
  import { router } from "./router.svelte.ts";
  import { machines } from "./state/machines.svelte.ts";
  import { session } from "./state/session.svelte.ts";
  import { nameOf } from "./status.ts";
  import TopBar from "./TopBar.svelte";

  const title = $derived(
    router.creating
      ? "New quadlet"
      : router.unit ? nameOf(router.unit.file) : router.machine ?? router.resource?.name ?? (PAGES.find(({ page }) => page === router.page)?.label ?? "Not found"),
  );
  /** Its list and side panel each scroll by themselves. */
  const panes = $derived(router.page === "apps");

  /** Not with the first load, which would be too big. */
  const resources = $derived(router.page === "resources" ? import("./pages/resources/Resources.svelte") : undefined);

  const updates = $derived(router.page === "updates" ? import("./pages/updates/Updates.svelte") : undefined);

  const settings = $derived(router.page === "settings" ? import("./pages/settings/Settings.svelte") : undefined);

  let jumping = $state(false);
  function key(event: KeyboardEvent) {
    // On a Mac the editor uses Ctrl+K itself.
    if (event.defaultPrevented || event.shiftKey || event.altKey || event.key.toLowerCase() !== "k") return;
    if (session.state !== "in" || !(event.ctrlKey || event.metaKey)) return;
    event.preventDefault();
    // One dialog at a time.
    if (!document.querySelector("dialog[open]")) jumping = true;
  }
</script>

<svelte:window onkeydown={key} />

<svelte:head>
  <title>{session.state === "out" ? "Log in" : title} · Sooth</title>
</svelte:head>

{#if session.state === "out"}
  <Login />
{:else if session.state === "in"}
  <div class={{ "mid:flex mid:h-dvh mid:flex-col": panes }}>
    <TopBar jump={() => (jumping = true)} />
    <!-- Always there, or a screen reader wouldn't notice the text appearing. -->
    <div role="status">
      {#if machines.link === "lost"}
        <p class="border-b border-warn bg-warn-soft px-4 py-2 font-medium text-warn mid:px-6">
          Lost the connection to sooth. Trying again…
        </p>
      {/if}
    </div>
    <main class={panes ? "mid:min-h-0 mid:flex-1" : "px-4 pt-6 pb-24 mid:px-6 mid:pb-6"}>
      {#if router.page === "overview"}
        <Overview />
      {:else if router.page === "apps"}
        <Apps />
      {:else if router.page === "machines"}
        <Machines />
      {:else if router.resource}
        {#await resources then page}
          {#if page}<page.default address={router.resource} />{/if}
        {:catch}
          <h1>{title}</h1>
          <p class="mt-2">Can't load this page. Sooth may have been updated: load it anew.</p>
        {/await}
      {:else if router.page === "updates"}
        {#await updates then page}
          {#if page}<page.default />{/if}
        {:catch}
          <h1>{title}</h1>
          <p class="mt-2">Can't load this page. Sooth may have been updated: load it anew.</p>
        {/await}
      {:else if router.page === "settings"}
        {#await settings then page}
          {#if page}<page.default />{/if}
        {:catch}
          <h1>{title}</h1>
          <p class="mt-2">Can't load this page. Sooth may have been updated: load it anew.</p>
        {/await}
      {:else}
        <h1>{title}</h1>
        <p class="mt-2 text-muted">There is nothing at this address.</p>
      {/if}
    </main>
  </div>
  {#if jumping}<Jump close={() => (jumping = false)} />{/if}
{/if}
