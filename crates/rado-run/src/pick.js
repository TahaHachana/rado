// Says what `this`, an element that a person chose, is, with selectors for it that work from `root`: an element that
// it is in, or without one the document. Those of an element outside of `root` start from the document.
function(root) {
/* SELECTORS */
  const MANY = 6;

  // The hosts of the shadow roots that it is in, the outermost first.
  const hosts = [];
  let outer = this;
  let isInside = false;
  let start;
  for (;;) {
    if (root && root.contains(outer)) {
      isInside = true;
      start = root;
      break;
    }
    start = outer.getRootNode();
    if (!start.host) break;
    outer = start.host;
    hosts.unshift(outer);
  }
  let prefix = '';
  let context = { root: start, known: new Map() };
  for (const host of hosts) {
    prefix += select(host, context) + ' >> ';
    context = { root: host.shadowRoot, known: new Map() };
  }

  const waysTo = (node, context) => {
    if (node === context.root) return [':self'];
    const found = new Set();
    for (const way of ways(node, context)) if (found.add(way).size === MANY) break;
    return [...found];
  };

  // The lists that it is in, the innermost first.
  const lists = [];
  for (let node = this; node && node !== context.root && lists.length < 3; node = node.parentElement) {
    const holder = node.parentNode;
    if (!holder?.children) break;
    const repeat = repeats(holder.children).find(({ members }) => members.includes(node));
    const selector = repeat && selectAll(repeat.members, holder.nodeType === 1 ? holder : null, context);
    if (!selector) continue;
    lists.push({
      selector: prefix + selector,
      tag: node.localName,
      count: repeat.members.length,
      // What was chosen, from its item.
      inner: waysTo(this, { root: node, known: new Map() })[0],
    });
  }

  const get = (name) => this.getAttribute(name) || '';
  const label = this.labels?.[0] ? squeeze(this.labels[0].textContent) : '';
  return {
    kind: this.localName,
    text: '',
    ...read(this),
    tag: this.localName,
    shown: squeeze((this.innerText ?? '').slice(0, 500)),
    selectors: waysTo(this, context).map((way) => prefix + way),
    lists,
    isInside,
    isNext: isNext(this),
    // What it may be called, best first.
    names: [get('itemprop'), get('name'), label, get('aria-label'), get('placeholder'), ...classes(this).filter(isLasting), get('id')].filter(Boolean),
  };
}
