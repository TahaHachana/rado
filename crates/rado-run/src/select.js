// Finds what one segment of a selector matches, starting from `this`: a document, a shadow root
// or an element. `VISIBLE` is replaced by the driver's own test. Returns an array of at most
// `limit` elements with a `total`, or a string saying what is wrong with the selector. With
// `enter`, returns what the elements hold instead: shadow roots, and iframes as they are.
function(segment, enter, limit) {
  const root = this;
  const isElement = root.nodeType === 1;
  // Without repeats, in the order of the document.
  const tidy = (nodes) =>
    nodes.length < 2
      ? nodes
      : [...new Set(nodes)].sort((a, b) => (a.compareDocumentPosition(b) & 4 ? -1 : 1));
  const collect = (nodes, get) => {
    const found = [];
    for (const node of nodes) {
      for (const other of get(node)) if (other) found.push(other);
    }
    return nodes.length === 1 ? found : tidy(found);
  };
  const element = (node) => (node.nodeType === 9 ? node.documentElement : node);
  const matching = (nodes, css) => [...nodes].filter((node) => node.matches(css));
  const following = (node) => {
    const found = [];
    while ((node = node.nextElementSibling)) found.push(node);
    return found;
  };
  const text = (node) => node.textContent.replace(/\s+/g, ' ').trim();
  const visible = (node) => (VISIBLE).call(node);

  const go = {
    ' ': (node, css) => node.querySelectorAll(css),
    '>': (node, css) => matching(node.children, css),
    '+': (node, css) => matching([element(node).nextElementSibling].filter(Boolean), css),
    '~': (node, css) => matching(following(element(node)), css),
  };
  const tests = {
    is: (found, wanted) => found === wanted,
    contains: (found, wanted) => found.includes(wanted),
    start: (found, wanted) => found.startsWith(wanted),
    end: (found, wanted) => found.endsWith(wanted),
  };
  const ops = {
    // `:scope` keeps every part of the selector below the current element.
    css: (_, css) => [...root.querySelectorAll(isElement ? ':scope ' + css : css)],
    go: (nodes, combinator, css) => collect(nodes, (node) => go[combinator](node, css)),
    filter: (nodes, css) => matching(nodes.map(element), css),
    parent: (nodes) => collect(nodes, (node) => [element(node).parentElement]),
    next: (nodes) => collect(nodes, (node) => [element(node).nextElementSibling]),
    prev: (nodes) => collect(nodes, (node) => [element(node).previousElementSibling]),
    closest: (nodes, css) =>
      collect(nodes, (node) => (node.nodeType === 11 ? [] : [element(node).closest(css)])),
    eq: (nodes, index) => nodes.slice(index, index + 1),
    last: (nodes) => nodes.slice(-1),
    visible: (nodes) => nodes.filter(visible),
    text: (nodes, test, wanted) => {
      if (test === 'matches') {
        const regex = new RegExp(wanted, 'i');
        return nodes.filter((node) => regex.test(text(node)));
      }
      wanted = wanted.replace(/\s+/g, ' ').trim().toLowerCase();
      return nodes.filter((node) => tests[test](text(node).toLowerCase(), wanted));
    },
  };

  const xpath = (expression) => {
    if (root.nodeType === 11) throw new SyntaxError('XPath does not work in a shadow root; use CSS');
    if (isElement) {
      // `//a` means the whole document in XPath; here it is relative to the element.
      expression = expression.replace(
        /"[^"]*"|'[^']*'|(^|\|)([\s(]*)\//g,
        (all, bar, before) => (bar === undefined ? all : bar + before + './'),
      );
    }
    const result = (root.ownerDocument || root).evaluate(expression, root, null, 7, null);
    const nodes = [];
    for (let i = 0; i < result.snapshotLength; i++) nodes.push(result.snapshotItem(i));
    if (nodes.some((node) => node.nodeType !== 1)) {
      throw new SyntaxError('the XPath must select elements, not text or attributes');
    }
    return nodes;
  };

  let found;
  try {
    if (segment.xpath !== undefined) {
      found = xpath(segment.xpath);
    } else {
      const each = segment.css.map((selector) =>
        selector.reduce((nodes, [op, ...args]) => ops[op](nodes, ...args), [root]),
      );
      found = each.length === 1 ? each[0] : tidy(each.flat());
    }
  } catch (e) {
    if (e.name === 'SyntaxError' || e.name === 'TypeError') return String(e.message);
    if (e instanceof DOMException) return e.message;
    throw e;
  }
  found = found.map(element).filter((node) => node && node.nodeType === 1);
  if (enter) {
    found = found
      .map((node) => node.shadowRoot || (/^(iframe|frame|object)$/i.test(node.tagName) ? node : null))
      .filter(Boolean);
  }
  const result = found.slice(0, limit);
  result.total = found.length;
  return result;
}
