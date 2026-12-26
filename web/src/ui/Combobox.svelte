<script lang="ts">
  import ChevronDown from "@lucide/svelte/icons/chevron-down";
  import type { HTMLInputAttributes } from "svelte/elements";

  interface Props extends HTMLInputAttributes {
    value: string;
    /** What can be chosen. Anything else can be typed. */
    options: string[];
    /** What the options are, for screen readers. */
    what: string;
  }
  let { value = $bindable(), options, what, class: look, ...rest }: Props = $props();
  const id = $props.id();

  let input: HTMLInputElement;
  let list: HTMLElement;
  let open = $state(false);
  /** Opened by hand it shows everything, not only what matches. */
  let filter = $state(false);
  let active = $state(-1);

  const shown = $derived(
    filter ? options.filter((o) => o.toLowerCase().includes(value.trim().toLowerCase())) : options,
  );
  const expanded = $derived(open && shown.length > 0);

  // On top of everything, or a dialog would cut it off.
  $effect(() => {
    void shown;
    if (!expanded) return list.hidePopover();
    list.showPopover();
    place();
  });

  function place() {
    if (!expanded) return;
    const box = input.getBoundingClientRect();
    const below = innerHeight - box.bottom;
    const above = below < list.offsetHeight + 8 && box.top > below;
    list.style.left = `${box.left}px`;
    list.style.width = `${box.width}px`;
    list.style.top = above ? "auto" : `${box.bottom + 4}px`;
    list.style.bottom = above ? `${innerHeight - box.top + 4}px` : "auto";
  }

  $effect(() => {
    if (expanded && active >= 0) list.children[active]?.scrollIntoView({ block: "nearest" });
  });

  function show(matching: boolean) {
    filter = matching;
    active = matching ? -1 : options.indexOf(value.trim());
    open = true;
  }

  function choose(option: string) {
    value = option;
    open = false;
  }

  function key(event: KeyboardEvent) {
    if (event.isComposing) return;
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (step && options.length > 0) {
      if (!expanded) show(false);
      else active = Math.min(Math.max(active + step, 0), shown.length - 1);
    } else if (event.key === "Enter" && expanded && active >= 0) {
      choose(shown[active] ?? value);
    } else if (event.key === "Escape" && expanded) {
      open = false;
      // Only the list closes, and not what it's in.
      event.stopPropagation();
    } else return;
    event.preventDefault();
  }
</script>

<!-- It isn't part of what scrolls, so it has to follow its field. A phone's
     keyboard moves the page as well. -->
<svelte:window onresize={place} onscrollcapture={(event) => event.target !== list && place()} />

<div class="relative">
  <input
    {...rest}
    bind:this={input}
    bind:value
    oninput={() => show(true)}
    onkeydown={key}
    onblur={() => (open = false)}
    role="combobox"
    aria-expanded={expanded}
    aria-controls={id}
    aria-autocomplete="list"
    aria-activedescendant={expanded && active >= 0 ? `${id}-${active}` : undefined}
    autocomplete="off"
    class={[look, options.length > 0 && "pr-11"]}
  />
  {#if options.length > 0}
    <!-- The keyboard has the arrow keys. The field keeps the focus. -->
    <button
      type="button"
      tabindex="-1"
      aria-label="Show {what}"
      onpointerdown={(event) => {
        event.preventDefault();
        input.focus();
        if (expanded) open = false;
        else show(false);
      }}
      class="absolute inset-y-0 right-0 flex w-11 items-center justify-center text-muted hover:text-ink"
    >
      <ChevronDown size={18} aria-hidden="true" />
    </button>
  {/if}
</div>
<ul
  bind:this={list}
  {id}
  popover="manual"
  role="listbox"
  aria-label={what}
  class="fixed inset-auto m-0 max-h-60 overflow-y-auto rounded-box border border-line-strong bg-surface py-1 text-ink shadow-dialog"
>
  {#each shown as option, i (option)}
    <!-- Pressing it mustn't take the focus from the field, which would close the list. -->
    <!-- svelte-ignore a11y_click_events_have_key_events (the field has the keys) -->
    <li
      id="{id}-{i}"
      role="option"
      aria-selected={i === active}
      onpointerdown={(event) => event.preventDefault()}
      onmousedown={(event) => event.preventDefault()}
      onclick={() => choose(option)}
      class={[
        "flex min-h-11 cursor-pointer items-center px-3 wrap-anywhere mid:min-h-9",
        i === active ? "bg-accent-soft" : "hover:bg-raised",
      ]}
    >
      {option}
    </li>
  {/each}
</ul>
