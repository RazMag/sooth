import { suggestAnswer } from "../../api/client.ts";
import { router, type UnitAddress, unitHref } from "../../router.svelte.ts";
import { edit } from "../../state/edit.svelte.ts";

/** Opens a container's quadlet with the line that says whether it answers on this port, for review
 *  like any other edit. */
export async function review(unit: UnitAddress, port: string, answers: boolean) {
  const suggestion = await suggestAnswer(unit.machine, unit.file, port, answers);
  edit.suggest(unit, suggestion);
  router.go(unitHref(unit));
}
