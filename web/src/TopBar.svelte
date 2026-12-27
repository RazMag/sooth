<script lang="ts">
  import Boxes from "@lucide/svelte/icons/boxes";
  import CircleArrowUp from "@lucide/svelte/icons/circle-arrow-up";
  import Database from "@lucide/svelte/icons/database";
  import House from "@lucide/svelte/icons/house";
  import Server from "@lucide/svelte/icons/server";
  import Search from "@lucide/svelte/icons/search";
  import Settings from "@lucide/svelte/icons/settings";
  import { PAGES } from "./pages.ts";
  import { router, type Page } from "./router.svelte.ts";
  import { machines } from "./state/machines.svelte.ts";
  import { linkStatus } from "./status.ts";
  import Logo from "./ui/Logo.svelte";
  import Status from "./ui/Status.svelte";

  let { jump }: { jump: () => void } = $props();

  const ICONS: Record<Page, typeof House> = {
    overview: House,
    apps: Boxes,
    resources: Database,
    updates: CircleArrowUp,
    machines: Server,
    settings: Settings,
  };
  const keys = /Mac|iP/.test(navigator.platform) ? "⌘K" : "Ctrl K";

  const old = $derived(machines.link === "lost");
  const online = $derived(machines.all.filter((m) => m.link.state === "online").length);
  // One word for each would take the whole bar.
  const many = $derived(machines.all.length > 3);
</script>

<header class="flex h-14 shrink-0 items-stretch gap-6 border-b border-line-strong bg-surface px-4 mid:px-6">
  <a href="/" class="flex items-center" aria-label="Sooth, overview"><Logo /></a>

  <!-- At the bottom on a phone, where a thumb reaches it. -->
  <nav
    aria-label="Sections"
    class="fixed inset-x-0 bottom-0 z-20 flex border-t border-line-strong bg-surface pb-[env(safe-area-inset-bottom)] mid:static mid:gap-1 mid:border-0 mid:pb-0"
  >
    {#each PAGES as { page, href, label } (page)}
      {const Icon = $derived(ICONS[page])}
      <a
        {href}
        aria-current={router.page === page ? "page" : undefined}
        class="flex h-14 min-w-0 flex-1 flex-col items-center justify-center gap-0.5 border-t-3 border-transparent text-tab font-medium text-muted hover:text-ink aria-[current=page]:border-accent aria-[current=page]:text-ink mid:h-auto mid:flex-none mid:border-t-0 mid:border-b-3 mid:px-2 wide:px-3 mid:pt-0.75 mid:text-body"
      >
        <Icon size={20} class="mid:hidden" aria-hidden="true" />
        {label}
      </a>
    {/each}
  </nav>

  <div class="ml-auto flex min-w-0 items-center gap-4">
    {#if machines.all.length > 0}
      <!-- The narrowest bar with all sections has no room for it. The pages say what is offline. -->
      <a
        href="/machines"
        aria-label="Machines: {online} of {machines.all.length} online"
        class="flex h-11 min-w-0 items-center gap-4 mid:hidden min-[800px]:flex text-label text-muted hover:text-ink"
      >
        <span class={["whitespace-nowrap", !many && "wide:hidden"]}>
          <Status
            word="{online} of {machines.all.length} online"
            tone={online === machines.all.length ? "ok" : "warn"}
            {old}
          />
        </span>
        {#if !many}
          {#each machines.all as machine (machine.id)}
            {const status = $derived(linkStatus(machine.link))}
            <span class="hidden wide:inline">
              <Status
                word={status.word === "Online" ? machine.id : `${machine.id}: ${status.word.toLowerCase()}`}
                tone={status.tone}
                {old}
              />
            </span>
          {/each}
        {/if}
      </a>
    {/if}
    <button
      type="button"
      onclick={jump}
      aria-label="Jump to"
      aria-keyshortcuts="Control+K Meta+K"
      title="Jump to ({keys})"
      class="-mr-3 flex size-11 shrink-0 items-center justify-center gap-2 rounded-box border-line-strong text-label text-muted hover:bg-raised hover:text-ink mid:mr-0 mid:size-9.5 mid:border wide:w-auto wide:px-3"
    >
      <Search size={18} aria-hidden="true" />
      <span class="hidden wide:inline">Jump to</span>
      <kbd class="hidden font-sans text-badge font-medium wide:inline">{keys}</kbd>
    </button>
  </div>
</header>
