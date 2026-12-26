<script lang="ts">
  import Apps from "./pages/apps/Apps.svelte";
  import Login from "./pages/login/Login.svelte";
  import Overview from "./pages/overview/Overview.svelte";
  import Settings from "./pages/settings/Settings.svelte";
  import { router } from "./router.svelte.ts";
  import { machines } from "./state/machines.svelte.ts";
  import { session } from "./state/session.svelte.ts";
  import { nameOf } from "./status.ts";
  import TopBar from "./TopBar.svelte";

  const TITLES = {
    overview: "Overview",
    apps: "Apps",
    resources: "Resources",
    updates: "Updates",
    machines: "Machines",
    settings: "Settings",
  };
  const title = $derived(
    router.creating
      ? "New quadlet"
      : router.unit ? nameOf(router.unit.file) : router.page ? TITLES[router.page] : "Not found",
  );
  /** Its list and side panel each scroll by themselves. */
  const panes = $derived(router.page === "apps");
</script>

<svelte:head>
  <title>{session.state === "out" ? "Log in" : title} · Sooth</title>
</svelte:head>

{#if session.state === "out"}
  <Login />
{:else if session.state === "in"}
  <div class={{ "mid:flex mid:h-dvh mid:flex-col": panes }}>
    <TopBar />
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
      {:else if router.page === "settings"}
        <Settings />
      {:else}
        <h1>{title}</h1>
        <p class="mt-2 text-muted">
          {router.page ? "This page isn't built yet." : "There is nothing at this address."}
        </p>
      {/if}
    </main>
  </div>
{/if}
