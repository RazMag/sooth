<script lang="ts">
  import Search from "@lucide/svelte/icons/search";
  import { tick } from "svelte";
  import type { Machine } from "../api/types.ts";
  import { RESOURCES } from "../resources.ts";
  import { machineHref, NEW, resourceHref, router, unitHref } from "../router.svelte.ts";
  import { actions } from "../state/actions.svelte.ts";
  import { machines } from "../state/machines.svelte.ts";
  import { statusOf } from "../status.ts";
  import { focusTitle } from "../ui/focus.ts";
  import { modal } from "../ui/modal.ts";
  import Status from "../ui/Status.svelte";
  import { find, type Target } from "./find.ts";

  let { close }: { close: () => void } = $props();
  const id = $props.id();

  let query = $state("");
  let active = $state(0);
  let list: HTMLElement;

  const live = (machine: Machine) => machines.link !== "lost" && machine.link.state === "online";
  const { targets, more } = $derived(find(query, machines.all, live));
  /** It may have become shorter. */
  const at = $derived(Math.min(active, targets.length - 1));

  $effect(() => list.children[at]?.scrollIntoView({ block: "nearest" }));

  function hrefOf(target: Target): string {
    switch (target.what) {
      case "page":
        return target.href;
      case "new":
        return NEW;
      case "machine":
        return machineHref(target.id);
      case "resource": {
        const { kind, machine, name } = target.resource;
        return resourceHref({ kind, machine: machine.id, name });
      }
      default:
        return unitHref(
          { machine: target.machine.id, file: target.unit.file },
          { tab: target.what === "logs" ? "logs" : null },
        );
    }
  }

  async function go(target: Target) {
    const left = router.go(hrefOf(target));
    close();
    // The editor says why.
    if (!left) return;
    if (target.what === "start" || target.what === "stop" || target.what === "restart") {
      void actions.run({ machine: target.machine.id, file: target.unit.file }, target.what);
    }
    await tick();
    focusTitle();
  }

  function key(event: KeyboardEvent) {
    // Nothing below hears of it.
    event.stopPropagation();
    if (event.isComposing) return;
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    const again = (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k";
    if (step) active = Math.max(0, Math.min(at + step, targets.length - 1));
    else if (event.key === "Escape" || again) close();
    else if (event.key === "Enter") {
      const target = targets[at];
      if (target) void go(target);
    } else return;
    event.preventDefault();
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions (Esc does the same) -->
<dialog
  {@attach modal}
  aria-label="Jump to"
  onkeydown={key}
  oncancel={(event) => {
    event.preventDefault();
    close();
  }}
  onclick={(event) => event.target === event.currentTarget && close()}
  class="mx-auto mt-3 mb-auto w-[calc(100%-1.5rem)] max-w-150 overflow-hidden rounded-dialog border border-line-strong bg-surface text-ink shadow-dialog backdrop:bg-scrim/50 mid:mt-[12dvh]"
>
  <!-- As high as the dialog can be, or a phone's keyboard would cover the end. -->
  <div class="flex max-h-[calc(100dvh-1.5rem)] flex-col mid:max-h-[70dvh]">
    <div class="relative shrink-0 border-b border-line-strong">
      <Search size={18} aria-hidden="true" class="pointer-events-none absolute inset-y-0 left-4 my-auto text-muted" />
      <!-- svelte-ignore a11y_autofocus (that's what it's opened for) -->
      <input
        autofocus
        bind:value={
          () => query,
          (now) => {
            query = now;
            active = 0;
          }
        }
        type="text"
        role="combobox"
        aria-expanded="true"
        aria-controls={id}
        aria-autocomplete="list"
        aria-activedescendant={at >= 0 ? `${id}-${at}` : undefined}
        aria-label="Jump to"
        placeholder="Jump to a container, page or machine"
        autocapitalize="off"
        autocomplete="off"
        spellcheck="false"
        enterkeyhint="go"
        class="h-13 w-full bg-transparent pr-4 pl-11 -outline-offset-2 placeholder:text-muted"
      />
    </div>
    <ul bind:this={list} {id} role="listbox" aria-label="Found" class="min-h-0 overflow-y-auto py-1">
      {#each targets as target, i (target.key)}
        <!-- svelte-ignore a11y_click_events_have_key_events (the field has the keys) -->
        <li
          id="{id}-{i}"
          role="option"
          aria-selected={i === at}
          onpointerdown={(event) => event.preventDefault()}
          onmousedown={(event) => event.preventDefault()}
          onclick={() => go(target)}
          class={[
            "flex min-h-11 cursor-pointer items-center justify-between gap-4 px-4 py-1",
            i === at ? "bg-accent-soft" : "hover:bg-raised",
          ]}
        >
          <span class="min-w-0">
            <span class="block truncate font-medium">{target.label}</span>
            {#if "unit" in target}
              <span class="block truncate text-label text-muted">
                {[machines.all.length > 1 && target.machine.id, target.unit.image ?? target.unit.kind].filter(Boolean).join(" · ")}
              </span>
            {:else if target.what === "resource" && machines.all.length > 1}
              <span class="block truncate text-label text-muted">{target.resource.machine.id}</span>
            {/if}
          </span>
          <span class="shrink-0 text-label text-muted">
            {#if "unit" in target}
              <Status {...statusOf(target.unit.state, target.unit.kind)} old={!live(target.machine)} />
            {:else if target.what === "resource"}
              <span class="first-letter:uppercase">{RESOURCES[target.resource.kind].one}</span>
            {:else}
              {{ page: "Page", machine: "Machine", new: "Action" }[target.what]}
            {/if}
          </span>
        </li>
      {/each}
    </ul>
    <!-- Always there, so that it's read out when it changes. -->
    <p role="status" class="shrink-0 px-4 pb-3 text-label text-muted empty:hidden">
      {#if targets.length === 0}Nothing matches.{:else if more > 0}{more} more. Type more of the name.{/if}
    </p>
    <p class="hidden shrink-0 border-t border-line px-4 py-2 text-label text-muted mid:block">
      Also <kbd class="font-mono text-ink">restart</kbd>, <kbd class="font-mono text-ink">start</kbd>,
      <kbd class="font-mono text-ink">stop</kbd> or <kbd class="font-mono text-ink">logs</kbd> and a name
    </p>
  </div>
</dialog>
