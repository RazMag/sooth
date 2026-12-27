<script lang="ts">
  import { untrack } from "svelte";
  import { machineAlerts, removeAlerts, setAlerts, testAlerts } from "../../api/client.ts";
  import type { AlertKind, Alerts, Machine } from "../../api/types.ts";
  import { ALERT } from "../../defaults.ts";
  import Button from "../../ui/Button.svelte";
  import Facts from "../../ui/Facts.svelte";
  import Field from "../../ui/Field.svelte";
  import Notice from "../../ui/Notice.svelte";
  import Segmented from "../../ui/Segmented.svelte";
  import Status from "../../ui/Status.svelte";
  import ConfirmDialog from "../apps/ConfirmDialog.svelte";
  import LoadProblem from "../apps/LoadProblem.svelte";
  import ProblemNotice from "../apps/ProblemNotice.svelte";

  let { machine, old }: { machine: Machine; old: boolean } = $props();

  let alerts = $state.raw<Alerts>();
  let failed = $state.raw<Error>();
  let attempt = $state(0);

  let changing = $state(false);
  let removing = $state(false);
  let busy = $state<"save" | "test" | "again">();
  let problem = $state.raw<{ title: string; error: Error }>();
  let sent = $state(false);

  let kind = $state<AlertKind>("ntfy");
  let url = $state("");
  let token = $state("");

  const KINDS: { value: AlertKind; label: string }[] = [
    { value: "ntfy", label: "ntfy" },
    { value: "webhook", label: "Webhook" },
  ];
  const STATES = {
    on: { word: "On", tone: "ok" },
    off: { word: "Off", tone: "quiet" },
    incomplete: { word: "Incomplete", tone: "warn" },
  } as const;
  const form = $derived(alerts && (changing || !alerts.to));

  // Nothing says when that changes, except for the defaults that belong to it.
  const folder = $derived(machine.folder);
  $effect(() => {
    void [attempt, folder];
    // It's read from the machine.
    // While something is being changed here, half of it is there already.
    if (!old && untrack(() => !busy && !removing)) void load();
  });

  let asked = 0;
  async function load() {
    const mine = ++asked;
    try {
      const now = await machineAlerts(machine.id);
      if (mine === asked) [alerts, failed] = [now, undefined];
    } catch (e) {
      if (mine === asked) failed = e as Error;
    }
  }

  async function run(what: NonNullable<typeof busy>, title: string, work: () => Promise<unknown>): Promise<boolean> {
    if (busy) return false;
    [busy, problem, sent] = [what, undefined, false];
    try {
      await work();
      return true;
    } catch (e) {
      problem = { title, error: e as Error };
      return false;
    } finally {
      // Also when it didn't work: some of it may be there.
      if (what !== "test") await load();
      busy = undefined;
    }
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    const to = { kind, url, token: token || null };
    if (!(await run("save", "Couldn't set up alerts", () => setAlerts(machine.id, to)))) return;
    changing = false;
    url = token = "";
  }

  const again = () => run("again", "Couldn't set up alerts", () => setAlerts(machine.id, null));

  async function test() {
    sent = await run("test", "The test didn't arrive", () => testAlerts(machine.id));
  }

  async function remove() {
    await removeAlerts(machine.id);
    problem = undefined;
    [sent, changing] = [false, false];
    await load();
  }

  const BOX = { autocapitalize: "off", autocomplete: "off", spellcheck: false } as const;
</script>

<div class="flex flex-col gap-6">
  {#if alerts || !old}
  <div class="max-w-150">
    <p>{machine.id} {alerts?.state === "on" ? "sends" : "can send"} you a message when one of its quadlets fails.</p>
    <p class="mt-1 text-label text-muted">
      It does so by itself, even when sooth isn't running. If something fails over and over, there is one message until it
      has run for ten minutes, and another if systemd gives up.
    </p>
  </div>
  {/if}

  {#if failed && !old}
    <LoadProblem title="Can't show the alerts" problem={failed} again={() => attempt++} />
  {:else if !alerts}
    <p class="max-w-150 text-muted">
      {old
        ? `Sooth can't reach ${machine.id}, so it can't show whether alerts are on. If they are, ${machine.id} still sends them as long as it's running and has a network connection.`
        : "Loading…"}
    </p>
  {:else}
    {#if !alerts.curl}
      <Notice tone="warn" title="curl is missing on this machine">
        <p>It sends the messages. Install it there, then check again.</p>
        <div class="mt-3"><Button disabled={old} onclick={() => attempt++}>Check again</Button></div>
      </Notice>
    {/if}
    {#if alerts.state === "incomplete"}
      <Notice tone="warn" title="Alerts aren't set up completely">
        <p>
          Something that belongs to them is missing, has been changed, or is from another version of sooth. Setting them up
          again replaces it.
        </p>
        <div class="mt-3 flex flex-wrap gap-2">
          {#if alerts.to}
            <Button disabled={old || !alerts.curl} busy={busy === "again"} onclick={again}>
              {busy === "again" ? "Setting up…" : "Set up again"}
            </Button>
          {:else}
            <Button disabled={old} onclick={() => (removing = true)}>Turn off</Button>
          {/if}
        </div>
      </Notice>
    {/if}

    {#if alerts.to}
      <section class="rounded-box border border-line-strong bg-surface p-5" aria-label="Alerts from {machine.id}">
        <Status {...STATES[alerts.state]} {old} />
        <div class="mt-4">
          <Facts
            facts={[
              { label: "Sent with", value: alerts.to.kind === "ntfy" ? "ntfy" : "Webhook" },
              { label: "To", value: alerts.to.host },
              { label: "Access token", value: alerts.to.token ? "Yes" : "None" },
            ]}
          />
        </div>
        {#if !changing}
          <div class="mt-4 flex flex-wrap gap-2 border-t border-line pt-4">
            <Button disabled={old || !alerts.curl} busy={busy === "test"} onclick={test}>{busy === "test" ? "Sending…" : "Send a test"}</Button>
            <Button
              disabled={old}
              onclick={() => {
                [changing, kind, problem, sent] = [true, alerts!.to!.kind, undefined, false];
              }}
            >
              Change
            </Button>
            <Button disabled={old} onclick={() => (removing = true)}>Turn off</Button>
          </div>
        {/if}
        <div role="status">{#if sent}<p class="mt-3">Sent. It should arrive in a moment.</p>{/if}</div>
      </section>
    {/if}

    {#if form}
      <form onsubmit={save} class="flex max-w-150 flex-col gap-4">
        <div><Segmented label="Send with" options={KINDS} bind:value={kind} /></div>
        <Field
          label="Address"
          hint={kind === "ntfy"
            ? "The server and a topic. On ntfy.sh, anyone who knows the topic can read it, so choose one that is hard to guess."
            : "It gets JSON with a title and a message, in a form that Slack, Discord and Mattermost take too."}
        >
          {#snippet children(box)}
            <input {...box} {...BOX} type="url" bind:value={url} required placeholder={kind === "ntfy" ? "https://ntfy.sh/my-topic" : "https://"} />
          {/snippet}
        </Field>
        <Field label="Access token (optional)" hint="Sent as Authorization: Bearer.">
          {#snippet children(box)}
            <input {...box} {...BOX} autocomplete="new-password" type="password" bind:value={token} />
          {/snippet}
        </Field>
        {#if changing}<p class="text-label text-muted">Type both anew: sooth doesn't show what is there, because it can be a secret.</p>{/if}
        {#if problem}<ProblemNotice title={problem.title} problem={problem.error} />{/if}
        <div class="flex flex-wrap gap-2">
          <Button look="main" type="submit" busy={busy === "save"} disabled={old || !alerts.curl}>
            {busy === "save" ? "Saving…" : changing ? "Save" : "Turn on"}
          </Button>
          {#if changing}
            <Button
              disabled={busy === "save"}
              onclick={() => {
                [changing, problem] = [false, undefined];
                url = token = "";
              }}
            >
              Cancel
            </Button>
          {/if}
        </div>
      </form>
    {:else if problem}
      <ProblemNotice title={problem.title} problem={problem.error} />
    {/if}

    {#if alerts.state !== "off"}
      <p class="max-w-150 text-label text-muted">
        No alerts about one of them? Give that quadlet a drop-in called
        <span class="font-mono wrap-anywhere">{ALERT}</span> with only a comment in it.
      </p>
    {/if}
  {/if}
</div>

{#if removing}
  <ConfirmDialog
    title="alerts from {machine.id}"
    words={{ title: "Turn off", button: "Turn off", doing: "Turning off…" }}
    act={remove}
    close={() => (removing = false)}
  >
    <p>Everything that belongs to them is removed from the machine, with the address. Nothing is restarted.</p>
  </ConfirmDialog>
{/if}
