<script lang="ts">
  interface Props {
    label: string;
    tabs: { href: string; label: string; current: boolean }[];
  }
  let { label, tabs }: Props = $props();

  /** On a phone there may be no room for all of them. */
  function showCurrent(nav: HTMLElement) {
    void tabs;
    const current = nav.querySelector<HTMLElement>("[aria-current=page]");
    if (current) nav.scrollLeft = current.offsetLeft - (nav.clientWidth - current.offsetWidth) / 2;
  }
</script>

<!-- Links, because each tab has an address. -->
<nav aria-label={label} class="relative flex gap-1 overflow-x-auto border-b border-line-strong" {@attach showCurrent}>
  {#each tabs as tab (tab.label)}
    <a
      href={tab.href}
      aria-current={tab.current ? "page" : undefined}
      class="flex h-11 shrink-0 items-center -outline-offset-2 border-b-3 border-transparent px-3 pt-0.75 font-medium text-muted hover:text-ink aria-[current=page]:border-accent aria-[current=page]:text-ink"
    >
      {tab.label}
    </a>
  {/each}
</nav>
