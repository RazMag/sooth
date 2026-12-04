// Shows "Reconnecting to this hub…" in the sidebar while the page's event
// stream (`sse-connect="/events"`) is down -- the hub restarting, or the
// network dropping -- and hides it once the stream is back. htmx's SSE
// extension does the reconnecting itself; this only reports it.
export function initConnection() {
  const body = document.body;
  body.addEventListener("htmx:sseError", () => {
    body.dataset.hubLost = "1";
  });
  body.addEventListener("htmx:sseOpen", () => {
    delete body.dataset.hubLost;
  });
}
