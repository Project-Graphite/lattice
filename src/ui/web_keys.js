(() => {
  if (window !== window.top) return;
  const page = window.chrome?.webview ?? window.webkit.messageHandlers.ipc;
  const post = page.postMessage.bind(page);
  const say = (key) => post("TOKEN" + key);
  const plain = { k: "palette", t: "web", w: "close", b: "panel", j: "notes", l: "address", i: "ask", "\\": "splitright", "`": "bottom" };
  const arrows = { arrowleft: "focusleft", arrowright: "focusright", arrowup: "focusup", arrowdown: "focusdown" };
  const spaces = { n: "newspace", l: "layouts", w: "closespace", m: "spaceout", pagedown: "nextspace", pageup: "previousspace" };
  addEventListener("pointerdown", (event) => event.isTrusted && say("focus"), true);
  addEventListener(
    "keydown",
    (event) => {
      if (!event.isTrusted || !event.ctrlKey || event.metaKey) return;
      const key = event.key.toLowerCase();
      if (location.origin === PAGE_KEEPS && !event.shiftKey && "kbjl".includes(key)) return;
      let name;
      if (event.altKey) name = key === "b" ? "rightside" : event.shiftKey && key === "n" ? "newwindow" : arrows[key] || spaces[key] || (/^[1-9]$/.test(key) ? "space" + key : undefined);
      else if (key === "tab") name = event.shiftKey ? "previous" : "next";
      else if (event.shiftKey) name = { p: "palette", "|": "splitdown", "~": "newbottom" }[key];
      else if (/^[1-9]$/.test(key)) name = "tab" + key;
      else name = plain[key];
      if (!name) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      say(name);
    },
    true,
  );
})();
