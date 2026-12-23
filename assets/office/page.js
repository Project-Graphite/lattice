(() => {
  const say = (kind, text) => window.ipc?.postMessage("office:" + kind + ":" + (text ?? ""));
  const all = (query, from = document) => [...from.querySelectorAll(query)];
  const body = document.body;
  const view = document.getElementById("view");

  let picked;
  document.addEventListener("selectionchange", () => {
    clearTimeout(picked);
    picked = setTimeout(() => say("selected", String(getSelection()).slice(0, 20000)), 150);
  });

  const spread = (line) => {
    const own = line.dataset.t ? line.dataset.t.split(";").map((stop) => stop.split(",")) : [];
    const box = line.getBoundingClientRect();
    const zero = box.left - parseFloat(getComputedStyle(line).marginLeft);
    const stops = own.map(([at, kind, leader]) => [Number(at), kind, leader]);
    const tabs = all(".t", line).filter((tab) => tab.closest("[data-t]") === line);
    tabs.forEach((tab, which) => {
      const from = tab.getBoundingClientRect().left - zero;
      const stop = stops.find(([at]) => at > from + 1);
      const hang = box.left - zero;
      if (!stop) {
        const next = from < hang - 1 ? hang : (Math.floor(from / 48) + 1) * 48;
        tab.style.width = Math.max(next - from, 4) + "px";
        return;
      }
      const [at, kind, leader] = stop;
      if (leader) tab.classList.add(leader);
      let taken = 0;
      if (kind !== "left") {
        const range = document.createRange();
        range.setStartAfter(tab);
        if (tabs[which + 1]) range.setEndBefore(tabs[which + 1]);
        else range.setEndAfter(line.lastChild);
        taken = range.getBoundingClientRect().width;
        if (kind === "center") taken /= 2;
      }
      const room = box.right - zero;
      tab.style.width = Math.max(Math.min(at, room) - from - taken - 1, 4) + "px";
    });
  };

  const word = () => {
    const lines = all("[data-t]");
    const seen = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (!entry.isIntersecting) continue;
          seen.unobserve(entry.target);
          spread(entry.target);
        }
      },
      { rootMargin: "1200px" },
    );
    lines.forEach((line) => seen.observe(line));
    const comments = all(".comment");
    if (comments.length) {
      body.classList.add("talked");
      const settle = () => {
        let floor = -Infinity;
        for (const comment of comments) {
          comment.style.marginTop = "";
          if (getComputedStyle(comment).position !== "absolute") continue;
          const box = comment.getBoundingClientRect();
          if (box.top < floor) comment.style.marginTop = floor - box.top + "px";
          floor = Math.max(box.top, floor) + box.height + 8;
        }
      };
      settle();
      addEventListener("resize", settle);
    }
  };

  const slides = () => {
    const figures = all("figure");
    const fit = () => {
      const sheet = figures[0]?.querySelector(".sheet");
      if (!sheet) return;
      const wide = Number(sheet.style.getPropertyValue("--w"));
      const tall = Number(sheet.style.getPropertyValue("--h"));
      const zoom = Math.min((innerWidth - 60) / wide, (innerHeight - 70) / tall, 2);
      document.documentElement.style.setProperty("--z", Math.max(zoom, 0.2));
      document.documentElement.style.setProperty("--w", wide);
    };
    fit();
    addEventListener("resize", fit);
    const here = () => {
      const middle = innerHeight / 3;
      const at = figures.findIndex((figure) => figure.getBoundingClientRect().bottom > middle);
      return at < 0 ? figures.length - 1 : at;
    };
    let told = -1;
    const tell = () => {
      const at = here();
      if (at !== told) say("slide", (told = at) + 1);
    };
    addEventListener("scroll", tell, { passive: true });
    tell();
    addEventListener("keydown", (event) => {
      if (event.target.tagName === "INPUT" || event.ctrlKey || event.altKey) return;
      const move = { PageDown: 1, ArrowRight: 1, " ": event.shiftKey ? -1 : 1, PageUp: -1, ArrowLeft: -1 }[event.key];
      if (!move) return;
      event.preventDefault();
      figures[Math.min(Math.max(here() + move, 0), figures.length - 1)]?.scrollIntoView();
    });
  };

  const text = async (address) => {
    const answer = await fetch(address);
    return answer.ok ? answer.text() : "";
  };
  let sheet = -1;
  let ready = Promise.resolve();
  const places = {};
  const filled = (part) => (part.ready ??= text(`/rows/${sheet}/${part.dataset.p}`).then((rows) => (part.innerHTML = rows)));
  const near = new IntersectionObserver(
    (entries) => {
      for (const { target, isIntersecting } of entries) {
        if (isIntersecting) filled(target);
        else if (target.ready && view.querySelectorAll(".part > table").length > 40) {
          target.ready = undefined;
          target.textContent = "";
        }
      }
    },
    { root: view, rootMargin: "1500px" },
  );
  const open = (which) => {
    if (which === sheet) return ready;
    places[sheet] = [view.scrollLeft, view.scrollTop];
    sheet = which;
    near.disconnect();
    all("nav button").forEach((button) => button.classList.toggle("on", Number(button.dataset.n) === which));
    ready = text(`/sheet/${which}`).then((page) => {
      view.innerHTML = page;
      view.scrollTo(...(places[which] ?? [0, 0]));
      all(".part", view).forEach((part) => near.observe(part));
      document.getElementById("at").textContent = "";
      document.getElementById("said").textContent = "";
    });
    try {
      sessionStorage.setItem("sheet", which);
    } catch {}
    return ready;
  };
  const name = (column) => {
    let word = "";
    for (let at = column + 1; at > 0; at = Math.floor((at - 1) / 26)) word = String.fromCharCode(65 + ((at - 1) % 26)) + word;
    return word;
  };
  const spot = (cell) => {
    const row = Number(cell.parentElement.querySelector("th").textContent) - 1;
    const left = cell.getBoundingClientRect().left - view.querySelector(".cells").getBoundingClientRect().left - 47;
    let column = 0;
    let far = 0;
    const columns = all("col", view.querySelector(".head"));
    if (cell.classList.contains("held")) far = -parseFloat(cell.style.left) + 48;
    let sum = cell.classList.contains("held") ? far : -left;
    for (let at = 1; at < columns.length; at++) {
      const wide = parseFloat(columns[at].style.width);
      if (sum + wide > 1 && wide > 0) {
        column = at - 1;
        break;
      }
      sum += wide;
    }
    return [row, column];
  };
  const choose = async (cell) => {
    all(".at", view).forEach((old) => old.classList.remove("at"));
    cell.classList.add("at");
    const [row, column] = spot(cell);
    const at = name(column) + (row + 1);
    document.getElementById("at").textContent = at;
    const inside = await text(`/cell/${sheet}/${row}/${column}`);
    if (document.getElementById("at").textContent !== at) return;
    document.getElementById("said").textContent = inside;
    const tab = document.querySelector("nav .on")?.textContent ?? "";
    say("cell", JSON.stringify([tab, at, inside]));
  };
  const show = async (which, row, column) => {
    await open(which);
    const part = all(".part", view).findLast((part) => Number(part.dataset.from) <= row);
    const top = view.querySelector(".head");
    if (part) await filled(part);
    const line = all("tr:not(.names)", view).find((line) => line.querySelector("th").textContent === String(row + 1));
    if (!line) return;
    const columns = all("col", top).slice(1);
    const left = columns.slice(0, column).reduce((sum, col) => sum + parseFloat(col.style.width), 0);
    const cell = [...line.querySelectorAll("td")].find((cell) => spot(cell)[1] === column) ?? line.querySelector("td");
    view.scrollTo({ left: Math.max(left - view.clientWidth / 2, 0), top: view.scrollTop + line.getBoundingClientRect().top - view.getBoundingClientRect().top - view.clientHeight / 2 });
    choose(cell);
  };
  const sheets = () => {
    const kept = Number(sessionStorage.getItem("sheet") ?? NaN);
    const first = Number(document.querySelector("nav .on")?.dataset.n ?? 0);
    open(document.querySelector(`nav [data-n="${kept}"]`) ? kept : first);
    document.querySelector("nav").addEventListener("click", (event) => {
      const button = event.target.closest("button");
      if (button) open(Number(button.dataset.n));
    });
    view.addEventListener("click", (event) => {
      const cell = event.target.closest("td");
      if (cell) choose(cell);
    });
  };

  const finder = document.createElement("div");
  finder.className = "finder";
  finder.hidden = true;
  finder.innerHTML = '<input spellcheck="false" placeholder="Find"><output></output><button title="Previous">↑</button><button title="Next">↓</button><button title="Close">✕</button>';
  body.append(finder);
  const [field, count, back, next, close] = finder.children;
  let hits = [];
  let at = -1;
  const paint = () => {
    count.textContent = !field.value ? "" : hits.length ? `${at + 1} of ${hits.length}` : "None";
  };
  const step = (move) => {
    if (!hits.length) return;
    at = (at + move + hits.length) % hits.length;
    paint();
    if (view) return show(...hits[at]);
    CSS.highlights.set("now", new Highlight(hits[at]));
    const box = hits[at].getBoundingClientRect();
    if (box.top < 60 || box.bottom > innerHeight - 40) scrollBy(0, box.top - innerHeight / 2);
  };
  const ranges = (wanted) => {
    const found = [];
    const blocks = all(view ? "td" : ".p, h1, h2, h3, h4, h5, h6, .slide p, .grid p, figcaption p, .comment div, .chart text");
    for (const block of blocks) {
      const nodes = [];
      let text = "";
      const walker = document.createTreeWalker(block, NodeFilter.SHOW_TEXT);
      while (walker.nextNode()) {
        const node = walker.currentNode;
        if (node.parentElement.closest(".p, h1, h2, h3, h4, h5, h6, p, text, .comment div") !== block) continue;
        nodes.push([text.length, node]);
        text += node.data;
      }
      const low = text.toLowerCase();
      if (low.length !== text.length) continue;
      const point = (offset) => {
        const [start, node] = nodes.findLast(([start]) => start <= offset);
        return [node, Math.min(offset - start, node.length)];
      };
      for (let from = low.indexOf(wanted); from >= 0 && found.length < 5000; from = low.indexOf(wanted, from + wanted.length)) {
        const range = new Range();
        range.setStart(...point(from));
        range.setEnd(...point(from + wanted.length));
        if (range.getClientRects().length) found.push(range);
      }
    }
    return found;
  };
  let asked;
  const look = async () => {
    const wanted = field.value.toLowerCase();
    CSS.highlights.clear();
    hits = [];
    at = -1;
    if (wanted && view) {
      const listed = await text("/find/" + encodeURIComponent(wanted));
      if (field.value.toLowerCase() !== wanted) return;
      hits = listed ? listed.split(" ").map((hit) => hit.split(",").map(Number)) : [];
    } else if (wanted) {
      hits = ranges(wanted);
      CSS.highlights.set("found", new Highlight(...hits));
    }
    paint();
    if (hits.length) {
      if (!view) at = hits.findIndex((hit) => hit.getBoundingClientRect().top >= 0) - 1;
      step(1);
    }
  };
  const start = () => {
    finder.hidden = false;
    const chosen = String(getSelection());
    if (chosen && chosen.length < 100 && !chosen.includes("\n")) field.value = chosen;
    field.focus();
    field.select();
    if (field.value) look();
  };
  const stop = () => {
    finder.hidden = true;
    CSS.highlights.clear();
  };
  field.addEventListener("input", () => {
    clearTimeout(asked);
    asked = setTimeout(look, 120);
  });
  field.addEventListener("keydown", (event) => {
    if (event.key === "Enter") step(event.shiftKey ? -1 : 1);
    if (event.key === "Escape") stop();
  });
  back.addEventListener("click", () => step(-1));
  next.addEventListener("click", () => step(1));
  close.addEventListener("click", stop);
  addEventListener("keydown", (event) => {
    if ((event.ctrlKey && event.key.toLowerCase() === "f") || event.key === "F3") {
      event.preventDefault();
      if (event.key === "F3" && !finder.hidden) step(event.shiftKey ? -1 : 1);
      else start();
    } else if (event.key === "Escape" && !finder.hidden) stop();
  });
  window.office = {
    find: start,
    changes(kind) {
      body.classList.remove("before", "after");
      if (kind) body.classList.add(kind);
    },
    looks(css, dim) {
      const zoom = document.documentElement.style.getPropertyValue("--z");
      document.documentElement.style.cssText = css;
      if (body.classList.contains("is-slides")) dispatchEvent(new Event("resize"));
      else document.documentElement.style.setProperty("--z", zoom);
      body.classList.toggle("dim", dim);
    },
  };
  if (document.documentElement.style.getPropertyValue("--dim") === "1") body.classList.add("dim");
  if (body.classList.contains("is-word")) word();
  else if (body.classList.contains("is-slides")) slides();
  else sheets();
})();
