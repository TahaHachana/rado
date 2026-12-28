// Defines `readText(element)`, all of its text (STP-3), `textsIn(element)`, the texts that stand directly in it, and
// `textBetween(start, end)`, the text from the element `start` up to the element `end` (STP-19).
const spaces = /[ \t\n\r\f]+/g;

const textsIn = (element) => {
  const texts = [''];
  for (const node of element.childNodes) {
    if (node.nodeType === 3 || node.nodeType === 4) texts[texts.length - 1] += node.data;
    // Comments show nothing, and frameworks put them inside texts.
    else if (node.nodeType === 1) texts.push('');
  }
  return texts.map((text) => text.replace(spaces, ' ').trim()).filter(Boolean);
};

const textBetween = (start, end, isAlone) => {
  let text = '';
  // How many line breaks come before the next text.
  let breaks = 0;
  const line = (count) => (breaks = Math.max(breaks, count));
  const add = (piece, isKept) => {
    if (!isKept) {
      piece = piece.replace(spaces, ' ');
      if (breaks || !text || /\s$/.test(text)) piece = piece.replace(/^ /, '');
    }
    if (!piece) return;
    if (breaks) text = text && text.replace(/ +$/, '') + '\n'.repeat(breaks);
    breaks = 0;
    text += piece;
  };
  const textOf = (node) => {
    const style = getComputedStyle(node.parentElement ?? start);
    if (style.visibility !== 'visible') return;
    const cases = { uppercase: 'toUpperCase', lowercase: 'toLowerCase' }[style.textTransform];
    add(cases ? node.data[cases]() : node.data, /^(pre|break-spaces)/.test(style.whiteSpace));
  };
  const walk = (node) => {
    if (node.nodeType === 3 || node.nodeType === 4) return textOf(node);
    if (node.nodeType !== 1) return;
    if (node.localName === 'br') {
      // Several make as many lines.
      breaks++;
      return;
    }
    const { display } = getComputedStyle(node);
    if (display === 'none') return;
    const isInline = /^(inline|contents|ruby|table-cell)/.test(display);
    const count = node.localName === 'p' ? 2 : 1;
    if (display === 'table-cell' && node.previousElementSibling && !breaks) add('\t', true);
    if (!isInline) line(count);
    for (const child of node.childNodes) if (!goOn(child)) break;
    if (!isInline) line(count);
  };
  let isOver = false;
  const goOn = (node) => {
    if (node === end) isOver = true;
    if (!isOver) walk(node);
    return !isOver;
  };
  // What follows `start` in its parent, then what follows that in its own, up to `end`.
  for (let node = start; node && !isOver; ) {
    if (!goOn(node) || isAlone) break;
    while (node && !node.nextSibling) {
      node = node.parentNode;
      if (node?.nodeType === 1 && !/^(inline|contents|table-cell)/.test(getComputedStyle(node).display)) line(1);
    }
    node = node?.nextSibling;
  }
  return text.trim();
};

// Whether an element folds away what is in it, or leaves it out until it is scrolled to. That is not
// laid out, so `innerText` lacks it.
const folds = (node) => {
  if (node.localName === 'details' && !node.open) return true;
  const how = getComputedStyle(node).contentVisibility;
  return how === 'hidden' || (how === 'auto' && !node.innerText?.trim());
};

// Whether an element is in what is folded away or left out, and would show without that.
const isFolded = (node) => {
  if (node.checkVisibility({ contentVisibilityAuto: true })) return false;
  let isIn = false;
  for (let inner = node; ; ) {
    if (getComputedStyle(inner).display === 'none') return false;
    const outer = inner.assignedSlot ?? inner.parentElement ?? inner.parentNode?.host;
    if (!outer) return isIn;
    const isSummary = outer.localName === 'details' && inner === outer.querySelector(':scope > summary');
    if (!isSummary && folds(outer)) isIn = true;
    inner = outer;
  }
};

const readText = (node) => {
  const shown = node.innerText;
  // Elements that are not HTML, such as SVG, have no innerText.
  if (shown === undefined) return node.textContent.trim();
  const length = (text) => text.replace(/\s+/g, '').length;
  if (length(shown) >= length(node.textContent)) return shown.trim();
  const holdsFolded = () =>
    [node, ...node.querySelectorAll('*')].some((inner) => folds(inner) && (inner.checkVisibility() || isFolded(inner)));
  return isFolded(node) || holdsFolded() ? textBetween(node, undefined, true) : shown.trim();
};
