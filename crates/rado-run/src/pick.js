// Says what `this`, an element that a person chose, is, with selectors for it that work from `root`: an element that
// it is in, or without one the document. Those of an element outside of `root` start from the document. `isInLoop` says
// whether they are for a loop, and so for other elements too.
function(isInLoop, root) {
/* SELECTORS */
/* FIELDS */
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
  let context = { root: start, known: new Map(), isInLoop };
  for (const host of hosts) {
    prefix += select(host, context) + ' >> ';
    context = { root: host.shadowRoot, known: new Map(), isInLoop };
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
    const repeat = repeats(holder.children, true).find(({ members }) => members.includes(node));
    if (!repeat) continue;
    // The header of a table is no row of it.
    const isHeader = (row) => node.localName === 'tr' && !row.querySelector('td');
    const members = repeat.members.filter((other) => other === node || !isHeader(other));
    const selector = selectAll(members, holder.nodeType === 1 ? holder : null, context);
    if (!selector) continue;
    lists.push({
      selector: prefix + selector,
      tag: node.localName,
      count: members.length,
      // What was chosen, from its item.
      inner: waysTo(this, { root: node, known: new Map(), isGeneral: true })[0],
      fields: propose(members),
    });
  }

  const get = (name) => this.getAttribute(name) || '';
  const label = this.labels?.[0] ? squeeze(this.labels[0].textContent) : '';
  const own = labelOf(this);
  return {
    kind: this.localName,
    text: '',
    ...read(this),
    tag: this.localName,
    shown: squeeze((this.innerText ?? '').slice(0, 500)),
    selectors: waysTo(this, context).map((way) => prefix + way),
    lists,
    number: numberIn(readText(this)),
    isInside,
    isNext: isNext(this),
    // Whether it is a link to something to save, rather than to a page.
    isFile: this.localName === 'a' && this.hasAttribute('href') && (this.hasAttribute('download')
      || /\.(pdf|zip|gz|tgz|7z|rar|csv|tsv|xlsx?|docx?|pptx?|od[pst]|rtf|txt|json|xml|epub|jpe?g|png|gif|webp|svg|avif|mp3|wav|ogg|mp4|webm|mov|apk|exe|dmg|iso)$/i.test(this.pathname)),
    // What it may be called, best first.
    names: [get('itemprop'), get('name'), label, get('aria-label'), get('placeholder'), own && !own.isPlain ? own.label.slice(0, -1) : '', ...classes(this).filter(isLasting), get('id'), own?.isPlain ? own.label : ''].filter(Boolean),
  };
}
