<script lang="ts">
  import Ellipsis from "@lucide/svelte/icons/ellipsis";

  interface Item {
    label: string;
    act: () => void;
    /** Why it can't be chosen now. */
    why?: string;
  }
  interface Props {
    label: string;
    /** Asked for when it opens: a page can have many menus. */
    items: () => Item[];
  }
  let { label, items }: Props = $props();
  const id = $props.id();

  let button: HTMLButtonElement;
  let list = $state.raw<HTMLElement>();
  let open = $state(false);

  const all = () => [...(list?.querySelectorAll<HTMLElement>("[role=menuitem]") ?? [])];

  /** On top of everything, or what it's in would cut it off. That way it isn't
   *  part of what scrolls either, so it has to follow its button. */
  function show(list: HTMLElement) {
    const place = () => {
      const box = button.getBoundingClientRect();
      const above = innerHeight - box.bottom < list.offsetHeight + 8 && box.top > innerHeight - box.bottom;
      list.style.right = `${document.documentElement.clientWidth - box.right}px`;
      list.style.top = above ? "auto" : `${box.bottom + 4}px`;
      list.style.bottom = above ? `${innerHeight - box.top + 4}px` : "auto";
    };
    const press = (event: Event) => {
      const inside = [button, list].some((part) => part.contains(event.target as Node));
      if (!inside) open = false;
    };
    list.showPopover();
    place();
    list.querySelector<HTMLElement>("[role=menuitem]")?.focus();
    const listening = new AbortController();
    const { signal } = listening;
    addEventListener("resize", place, { signal });
    addEventListener("scroll", place, { signal, capture: true });
    addEventListener("pointerdown", press, { signal, capture: true });
    return () => listening.abort();
  }

  function close() {
    open = false;
    button.focus();
  }

  function key(event: KeyboardEvent) {
    const items = all();
    const at = items.indexOf(document.activeElement as HTMLElement);
    const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: -1 }[event.key];
    if (to !== undefined) items.at(to % items.length)?.focus();
    else if (event.key === "Escape" || event.key === "Tab") close();
    else return;
    // Only the menu hears of it, and not what it's in.
    event.stopPropagation();
    event.preventDefault();
  }
</script>

<button
  bind:this={button}
  type="button"
  aria-label={label}
  title={label}
  aria-haspopup="menu"
  aria-expanded={open}
  aria-controls={open ? id : undefined}
  onclick={() => (open = !open)}
  class="flex size-11 items-center justify-center rounded-box text-muted hover:bg-surface hover:text-ink mid:size-9.5"
>
  <Ellipsis size={18} aria-hidden="true" />
</button>
{#if open}
  <!-- svelte-ignore a11y_interactive_supports_focus (its items have it) -->
  <div
    bind:this={list}
    {@attach show}
    {id}
    popover="manual"
    role="menu"
    aria-label={label}
    onkeydown={key}
    class="fixed inset-auto m-0 min-w-44 rounded-box border border-line-strong bg-surface py-1 text-ink shadow-dialog"
  >
    {#each items() as { label, act, why } (label)}
      <button
        type="button"
        role="menuitem"
        tabindex="-1"
        aria-disabled={why ? true : undefined}
        onclick={() => {
          if (why) return;
          close();
          act();
        }}
        class="flex min-h-11 w-full flex-col justify-center px-4 py-1 text-left hover:bg-raised aria-disabled:text-muted mid:min-h-9"
      >
        {label}
        {#if why}<span class="text-label">{why}</span>{/if}
      </button>
    {/each}
  </div>
{/if}
