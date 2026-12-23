<script lang="ts">
  import type { Tone } from "../status.ts";

  interface Props {
    word: string;
    tone: Tone;
    /** For what isn't known to be true any more. */
    old?: boolean;
  }
  let { word, tone, old = false }: Props = $props();

  const DOTS: Record<Tone, string> = {
    ok: "bg-ok",
    bad: "bg-bad",
    warn: "bg-warn",
    quiet: "border-2 border-muted",
  };
</script>

<!-- Always a dot and a word: colour alone says nothing to some people. -->
<span class="inline-flex items-center gap-2 whitespace-nowrap">
  <span class={["size-2.5 shrink-0 rounded-full", old ? "border-2 border-muted" : DOTS[tone]]}></span>
  <span class={!old && tone === "bad" ? "font-bold text-bad" : ""}>{word}</span>
</span>
