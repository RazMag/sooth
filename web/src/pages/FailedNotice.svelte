<script lang="ts">
  import type { Snippet } from "svelte";
  import type { UnitLook } from "../api/types.ts";
  import { plain } from "../log.ts";
  import type { UnitAddress } from "../router.svelte.ts";
  import { clock } from "../state/clock.svelte.ts";
  import { ago, nameOf, whyFailed } from "../status.ts";
  import ErrorText from "../ui/ErrorText.svelte";
  import Notice from "../ui/Notice.svelte";

  interface Props {
    address: UnitAddress;
    look?: UnitLook;
    /** Its machine, if there are others. */
    on?: string;
    /** Its logs. */
    href?: string;
    children?: Snippet;
  }
  let { address, look, on, href, children }: Props = $props();
</script>

<!-- Why it isn't running. On Overview it's there at once, and says why once that's known. -->
{#if look?.result || children}
  <Notice tone="bad" title="{nameOf(address.file)}{on ? ` on ${on}` : ""} failed{look?.since ? ` ${ago(look.since, clock.now)}` : ""}">
    {#if look?.result}<p>{whyFailed(look.result)}</p>{/if}
    {#if look?.said}
      <p class="mt-1 text-label">The last line of its log:</p>
      <ErrorText text={plain(look.said)} />
    {/if}
    <div class="mt-2 flex flex-wrap items-center gap-x-4 gap-y-2 empty:hidden">
      {@render children?.()}
      {#if href}
        <a {href} class="flex min-h-11 items-center font-medium text-accent hover:underline mid:min-h-0">View logs</a>
      {/if}
    </div>
  </Notice>
{/if}
