(() => {
  if (window !== window.top) return;
  const page = window.chrome?.webview ?? window.webkit.messageHandlers.ipc;
  const post = page.postMessage.bind(page);
  const say = (key) => post("TOKEN" + key);
  const shortcuts = SHORTCUTS;
  addEventListener("pointerdown", (event) => event.isTrusted && say("focus"), true);
  addEventListener("keyup", (event) => event.isTrusted && event.key === "Control" && say("released"), true);
  addEventListener(
    "keydown",
    (event) => {
      const isFromAgent = event.location === KeyboardEvent.DOM_KEY_LOCATION_LEFT;
      if (!event.isTrusted || !event.ctrlKey || event.metaKey || isFromAgent) return;
      const key = event.key.toLowerCase();
      if (location.origin === PAGE_KEEPS && !event.shiftKey && "kbjl".includes(key)) return;
      const alt = event.altKey ? "alt+" : "";
      const name = shortcuts[alt + (event.shiftKey ? "shift+" : "") + key] || (alt && shortcuts[alt + key]);
      if (!name) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      say(name);
    },
    true,
  );
  addEventListener("keydown", (event) => {
    const name = { f: "find", d: "star" }[event.key.toLowerCase()];
    if (!name || !event.isTrusted || event.defaultPrevented || !event.ctrlKey || event.shiftKey || event.altKey || event.metaKey) return;
    event.preventDefault();
    say(name);
  });
})();
