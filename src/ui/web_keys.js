(() => {
  const say = (key) => window.ipc.postMessage("lattice:" + key);
  const plain = { k: "palette", t: "web", w: "close", b: "panel", j: "notes", l: "address" };
  addEventListener(
    "keydown",
    (event) => {
      if (!event.ctrlKey || event.altKey || event.metaKey) return;
      const key = event.key.toLowerCase();
      if (location.origin === PAGE_KEEPS && !event.shiftKey && "kbjl".includes(key)) return;
      let name;
      if (key === "tab") name = event.shiftKey ? "previous" : "next";
      else if (event.shiftKey) name = key === "p" ? "palette" : undefined;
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
