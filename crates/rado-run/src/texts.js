// Defines `textsIn(element)`, the texts that stand directly in an element, and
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

const textBetween = (start, end) => {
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
    if (!goOn(node)) break;
    while (node && !node.nextSibling) {
      node = node.parentNode;
      if (node?.nodeType === 1 && !/^(inline|contents|table-cell)/.test(getComputedStyle(node).display)) line(1);
    }
    node = node?.nextSibling;
  }
  return text.trim();
};
