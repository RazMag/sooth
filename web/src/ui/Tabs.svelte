<script lang="ts">
  interface Props {
    label: string;
    tabs: { href: string; label: string; current: boolean }[];
  }
  let { label, tabs }: Props = $props();
</script>

<!-- Links, because each tab has an address. -->
<nav aria-label={label} class="flex gap-1 border-b border-line-strong">
  {#each tabs as tab (tab.label)}
    <a
      href={tab.href}
      aria-current={tab.current ? "page" : undefined}
      class="-mb-px flex h-11 items-center border-b-3 border-transparent px-3 pt-0.75 font-medium text-muted hover:text-ink aria-[current=page]:border-accent aria-[current=page]:text-ink"
    >
      {tab.label}
    </a>
  {/each}
</nav>
