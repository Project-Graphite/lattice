(() => {
  if (window !== window.top) return;
  const page = window.chrome?.webview ?? window.webkit.messageHandlers.ipc;
  const post = page.postMessage.bind(page);
  const say = (key) => post("TOKEN" + key);
  const plain = { k: "palette", t: "web", w: "close", b: "panel", j: "notes", l: "address", i: "ask", "\\": "splitright", "`": "bottom", pagedown: "next", pageup: "previous" };
  const arrows = { arrowleft: "focusleft", arrowright: "focusright", arrowup: "focusup", arrowdown: "focusdown" };
  const spaces = { n: "newspace", l: "layouts", w: "closespace", m: "spaceout", pagedown: "nextspace", pageup: "previousspace" };
  addEventListener("pointerdown", (event) => event.isTrusted && say("focus"), true);
  addEventListener("keyup", (event) => event.isTrusted && event.key === "Control" && say("released"), true);
  addEventListener(
    "keydown",
    (event) => {
      const isFromAgent = event.location === KeyboardEvent.DOM_KEY_LOCATION_LEFT;
      if (!event.isTrusted || !event.ctrlKey || event.metaKey || isFromAgent) return;
      const key = event.key.toLowerCase();
      if (location.origin === PAGE_KEEPS && !event.shiftKey && "kbjl".includes(key)) return;
      let name;
      if (event.altKey) name = key === "b" ? "rightside" : event.shiftKey && key === "n" ? "newwindow" : event.shiftKey && key === "m" ? "tabout" : arrows[key] || spaces[key] || (/^[1-9]$/.test(key) ? "space" + key : undefined);
      else if (key === "tab") name = event.shiftKey ? "earlier" : "recent";
      else if (event.shiftKey) name = { p: "commands", "|": "splitdown", "~": "newbottom" }[key];
      else if (/^[1-9]$/.test(key)) name = "tab" + key;
      else name = plain[key];
      if (!name) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      say(name);
    },
    true,
  );
  addEventListener("keydown", (event) => {
    if (!event.isTrusted || event.defaultPrevented || !event.ctrlKey || event.shiftKey || event.altKey || event.metaKey || event.key.toLowerCase() !== "f") return;
    event.preventDefault();
    say("find");
  });
})();
