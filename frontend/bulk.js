// The Services bulk bar (`templates::services::bulk_bar`): ticking a row's
// `.row-select` checkbox shows the bar with the count and fills its hidden
// `units` field; "Clear" unticks everything. A `/rows` refresh replaces the
// checkboxes, so the bar re-counts after any htmx swap.
//
// A change (Restart, Start, Stop, Move, Copy) first loads its plan into
// `#bulk-plan` above the bar (`templates::bulk::plan_panel`). Running the
// plan answers into the bar's result line, closes the plan and unticks the
// rows. Changing the selection or Cancel closes a plan, since it no longer
// matches what's ticked.
export function initBulk() {
  const closePlan = () => {
    const plan = document.getElementById("bulk-plan");
    if (plan) plan.replaceChildren();
  };
  const sync = () => {
    const bar = document.getElementById("bulk-bar");
    if (!bar) return;
    const picked = [...document.querySelectorAll("input.row-select:checked")];
    bar.hidden = picked.length === 0;
    bar.querySelector("[data-bulk-count]").textContent = String(picked.length);
    bar.elements.units.value = picked.map((c) => c.value).join(",");
    if (picked.length === 0) closePlan();
  };
  const untick = () => {
    for (const c of document.querySelectorAll("input.row-select:checked")) c.checked = false;
    const bar = document.getElementById("bulk-bar");
    if (!bar) return;
    bar.elements.units.value = "";
    bar.querySelector("[data-bulk-count]").textContent = "0";
  };

  document.addEventListener("change", (e) => {
    if (e.target.matches("input.row-select")) {
      const result = document.getElementById("bulk-result");
      if (result) result.textContent = "";
      closePlan();
      sync();
    }
  });
  document.addEventListener("click", (e) => {
    if (e.target.closest("[data-bulk-clear]")) {
      untick();
      sync();
    } else if (e.target.closest("[data-bulk-cancel]")) {
      closePlan();
    }
  });
  document.body.addEventListener("htmx:afterSwap", (e) => {
    // Swaps inside the plan (its steps re-asked) don't touch the rows.
    if (e.target.closest && e.target.closest("#bulk-plan")) return;
    sync();
  });
  document.body.addEventListener("htmx:beforeRequest", (e) => {
    // A new plan or a tag check: clear the last result line.
    if (e.target.closest && e.target.closest("#bulk-bar")) {
      const result = document.getElementById("bulk-result");
      if (result) result.textContent = "";
    }
  });
  document.body.addEventListener("htmx:afterRequest", (e) => {
    if (e.target.id !== "bulk-plan-form" || !e.detail.successful) return;
    closePlan();
    untick();
    // Keep the bar up with its result.
    const bar = document.getElementById("bulk-bar");
    if (bar) bar.hidden = false;
  });
}
