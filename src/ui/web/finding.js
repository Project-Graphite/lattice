(() => {
  const [isCounted, text, isCase, isWord, at, count] = WANTED;
  const [left, bottom] = [LEFT * innerWidth, BOTTOM * innerHeight];
  const boxes = (range) => [...range.getClientRects()];
  const isHidden = (range) => boxes(range).some((box) => box.width && box.right > left && box.left < innerWidth && box.top < bottom && box.bottom > 0);
  const spots = [];
  const chosen = getSelection();
  if (isCounted && document.body) {
    const wanted = text.trim().split(/\s+/).map((word) => word.replace(/[\\^$.*+?()[\]{}|\/]/g, "\\$&")).join("\\s+");
    const pattern = new RegExp(isWord ? `(?<![\\p{L}\\p{N}_])${wanted}(?![\\p{L}\\p{N}_])` : wanted, isCase ? "gu" : "giu");
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    while (walker.nextNode()) {
      const node = walker.currentNode;
      const found = [...node.data.matchAll(pattern)];
      if (!found.length || !node.parentElement.checkVisibility({ visibilityProperty: true })) continue;
      for (const match of found) spots.push([node, match.index, match.index + match[0].length]);
    }
  }
  const range = ([node, from, until]) => {
    const range = document.createRange();
    range.setStart(node, from);
    range.setEnd(node, until);
    return range;
  };
  const known = !isCounted ? (chosen.rangeCount ? [chosen.getRangeAt(0)] : []) : (spots.length === count ? spots.slice(at, at + 1) : spots).map(range);
  const hidden = known.find(isHidden);
  if (!hidden) return 0;
  for (let part = hidden.startContainer.parentElement; part && isHidden(hidden); part = part.parentElement) {
    if (part.scrollTop > 0) part.scrollBy({ top: hidden.getBoundingClientRect().top - bottom, behavior: "instant" });
  }
  return isHidden(hidden) ? hidden.getBoundingClientRect().bottom / innerHeight : 0;
})()
