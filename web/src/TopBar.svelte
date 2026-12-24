<script lang="ts">
  import Boxes from "@lucide/svelte/icons/boxes";
  import CircleArrowUp from "@lucide/svelte/icons/circle-arrow-up";
  import Database from "@lucide/svelte/icons/database";
  import House from "@lucide/svelte/icons/house";
  import Server from "@lucide/svelte/icons/server";
  import Settings from "@lucide/svelte/icons/settings";
  import { router, type Page } from "./router.svelte.ts";
  import { machines } from "./state/machines.svelte.ts";
  import { linkStatus } from "./status.ts";
  import Logo from "./ui/Logo.svelte";
  import Status from "./ui/Status.svelte";

  const SECTIONS: { page: Page; href: string; label: string; icon: typeof House }[] = [
    { page: "overview", href: "/", label: "Overview", icon: House },
    { page: "apps", href: "/apps", label: "Apps", icon: Boxes },
    { page: "resources", href: "/resources", label: "Resources", icon: Database },
    { page: "updates", href: "/updates", label: "Updates", icon: CircleArrowUp },
    { page: "machines", href: "/machines", label: "Machines", icon: Server },
    { page: "settings", href: "/settings", label: "Settings", icon: Settings },
  ];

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
    class="fixed inset-x-0 bottom-0 z-10 flex border-t border-line-strong bg-surface pb-[env(safe-area-inset-bottom)] mid:static mid:gap-1 mid:border-0 mid:pb-0"
  >
    {#each SECTIONS as { page, href, label, icon: Icon } (page)}
      <a
        {href}
        aria-current={router.page === page ? "page" : undefined}
        class="flex h-14 min-w-0 flex-1 flex-col items-center justify-center gap-0.5 border-t-3 border-transparent text-tab font-medium text-muted hover:text-ink aria-[current=page]:border-accent aria-[current=page]:text-ink mid:h-auto mid:flex-none mid:border-t-0 mid:border-b-3 mid:px-3 mid:pt-0.75 mid:text-body"
      >
        <Icon size={20} class="mid:hidden" aria-hidden="true" />
        {label}
      </a>
    {/each}
  </nav>

  {#if machines.all.length > 0}
    <a
      href="/machines"
      aria-label="Machines: {online} of {machines.all.length} online"
      class="ml-auto flex min-w-0 items-center gap-4 text-label text-muted hover:text-ink"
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
</header>
