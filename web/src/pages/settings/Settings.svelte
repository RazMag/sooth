<script lang="ts">
  import { Problem, setChecks, settings } from "../../api/client.ts";
  import type { Settings } from "../../api/types.ts";
  import { session } from "../../state/session.svelte.ts";
  import { theme } from "../../state/theme.svelte.ts";
  import { plural } from "../../status.ts";
  import Button from "../../ui/Button.svelte";
  import Facts from "../../ui/Facts.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Segmented from "../../ui/Segmented.svelte";
  import Select from "../../ui/Select.svelte";
  import LoadProblem from "../apps/LoadProblem.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";
  import AuthorForm from "./AuthorForm.svelte";
  import PasswordForm from "./PasswordForm.svelte";
  import Section from "./Section.svelte";

  let busy = $state(false);
  let error = $state("");

  async function logOut() {
    busy = true;
    error = "";
    try {
      await session.end();
    } catch (e) {
      error = e instanceof Problem ? e.message : "Something went wrong. Try again.";
    } finally {
      busy = false;
    }
  }

  let now = $state.raw<Settings>();
  let failed = $state.raw<Error>();
  async function load() {
    try {
      [now, failed] = [await settings(), undefined];
    } catch (e) {
      failed = e as Error;
    }
  }
  void load();

  const often = (hours: number) => (hours % 24 === 0 ? plural(hours / 24, "day") : plural(hours, "hour"));
  // Another one can be in the file.
  const hours = $derived([...new Set([1, 3, 6, 12, 24, 7 * 24, now?.checkHours ?? 6])].sort((a, b) => a - b));
  let checksFailed = $state.raw<Error>();
  async function check(hours: string) {
    const before = now;
    if (!before) return;
    [now, checksFailed] = [{ ...before, checkHours: Number(hours) }, undefined];
    try {
      await setChecks(Number(hours));
    } catch (e) {
      [now, checksFailed] = [before, e as Error];
    }
  }

  const facts = $derived(
    now
      ? [
          { label: "Version", value: now.version },
          { label: "Settings file", value: now.config },
          { label: "Address", value: now.address },
          ...(now.quadlets ? [{ label: "Quadlet folder of this machine", value: now.quadlets }] : []),
          { label: "Logs out after", value: `${lasting(now.idle)} without use` },
          { label: "Login cookie", value: now.secure ? "Over HTTPS only" : "Over HTTP too" },
        ]
      : [],
  );
  function lasting(seconds: number): string {
    const hours = Math.round(seconds / 3600);
    return hours < 1 ? plural(Math.max(1, Math.round(seconds / 60)), "minute") : often(hours);
  }
</script>

<div class="mx-auto max-w-220">
  <h1>Settings</h1>
  <Section title="This browser">
    <div class="flex flex-wrap items-center justify-between gap-3">
      <div>
        <p class="font-medium">Theme</p>
        <p class="text-label text-muted">System follows your device.</p>
      </div>
      <Segmented
        label="Theme"
        options={[
          { value: "system", label: "System" },
          { value: "light", label: "Light" },
          { value: "dark", label: "Dark" },
        ]}
        bind:value={theme.current}
      />
    </div>
    <div class="mt-4 flex flex-wrap items-center justify-between gap-3 border-t border-line pt-4">
      <div>
        <p class="font-medium">Log out</p>
        <p class="text-label text-muted">Other browsers stay logged in.</p>
      </div>
      <Button onclick={logOut} {busy}>Log out</Button>
    </div>
    {#if error}
      <div class="mt-4" role="alert"><Notice tone="bad" title="Couldn't log out">{error}</Notice></div>
    {/if}
  </Section>
  {#if failed}
    <div class="mt-5"><LoadProblem title="Can't show the other settings" problem={failed} again={load} /></div>
  {/if}
  {#if now}
    <PasswordForm />
    <Section title="New versions">
      <div class="flex flex-wrap items-center justify-between gap-3">
        <div class="max-w-120">
          <p class="font-medium">Ask registries again after</p>
          <p class="text-label text-muted">
            Sooth asks when someone opens Overview or Updates and the last answer is older than this. Most registries limit how often they can be asked.
          </p>
        </div>
        <Select
          label="Ask registries again after"
          options={hours.map((one) => ({ value: String(one), label: often(one) }))}
          value={String(now.checkHours)}
          change={check}
        />
      </div>
      {#if checksFailed}<div class="mt-4"><ProblemNotice title="Can't change it" problem={checksFailed} /></div>{/if}
    </Section>
    {#key `${now.ownAuthor} ${now.author.name} ${now.author.email}`}
      <AuthorForm author={now.author} own={now.ownAuthor} reread={load} />
    {/key}
    <Section title="Sooth itself" text="These come from the settings file, or from variables that begin with SOOTH_. After changing them, restart sooth.">
      <Facts {facts} />
    </Section>
  {/if}
</div>
