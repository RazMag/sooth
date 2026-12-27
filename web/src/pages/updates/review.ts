import { suggestUpdates } from "../../api/client.ts";
import type { WantedUpdates } from "../../api/types.ts";
import { router, type UnitAddress, unitHref } from "../../router.svelte.ts";
import { edit } from "../../state/edit.svelte.ts";

/** Opens the quadlet with another tag, or with updates turned on or off, for review like any
 *  other edit. It can be the `.image` that has the tag. */
export async function review({ machine, file }: UnitAddress, wanted: WantedUpdates) {
  const suggestion = await suggestUpdates(machine, file, wanted);
  const unit = { machine, file: suggestion.file };
  // Podman looks at both only when it makes the container.
  edit.suggest(unit, suggestion, { harmless: false });
  router.go(unitHref(unit));
}
