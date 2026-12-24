// Lists what can be seen in `this`, an element, with selectors that work from `root`: an element,
// or without one the document or shadow root that holds it. Every selector was tried, and matches
// only what it is given for. Stops after `limit` lines.
function(limit, root) {
/* SELECTORS */
  const lines = [];
  let hidden = 0;
  let more = false;

  const add = (line) => {
    if (lines.length >= limit) {
      more = true;
      return false;
    }
    lines.push(line);
    return true;
  };

  // `group` is the line of the group whose first item it is in.
  const walk = (node, context, depth, group) => {
    if (more || SKIP.has(node.localName)) return;
    if (isGone(node)) {
      hidden++;
      return;
    }
    const line = isShown(node) ? read(node) : null;
    const at = lines.length;
    if (line) {
      const selector = context.prefix + select(node, context);
      if (!add({ depth, group, tag: node.localName, selector, ...line })) return;
    }
    if (/^(input|select|textarea|iframe|frame|img)$/.test(node.localName) || (line?.text && isSimple(node))) return;
    const next = line ? depth + 1 : depth;
    if (node.shadowRoot) {
      const prefix = `${context.prefix}${select(node, context)} >> `;
      visit(node.shadowRoot, { root: node.shadowRoot, prefix, known: new Map() }, next, group);
    }
    visit(node, context, next, group);
    // What only says the same again.
    const inner = lines[at + 1];
    if (line?.text && lines.length === at + 2 && !more && inner.kind === inner.tag && inner.text === line.text) lines.pop();
    // A part of the page with nothing in it says nothing.
    if (line?.part && lines.length === at + 1 && !more && !line.text) lines.pop();
  };

  // Lists what is in an element or a shadow root.
  const visit = (holder, context, depth, group) => {
    if (!holder.children.length) return;
    const parent = holder.nodeType === 1 ? holder : null;
    const groupOf = new Map();
    for (const repeat of repeats(holder.children)) {
      repeat.shown = repeat.members.filter((node) => !isGone(node));
      if (!repeat.shown.length) continue;
      repeat.selector = selectAll(repeat.members, parent, context);
      if (repeat.selector) for (const node of repeat.members) groupOf.set(node, repeat);
    }
    for (const node of holder.children) {
      if (more) return;
      const repeat = groupOf.get(node);
      if (!repeat) {
        walk(node, context, depth, group);
      } else if (node === repeat.shown[0]) {
        const { members, shown, selector, tag } = repeat;
        const others = shown.length > 5 ? [...shown.slice(1, 4), shown.at(-1)] : shown.slice(1);
        const line = {
          depth, group, tag, kind: 'group', text: '', selector: context.prefix + selector,
          count: members.length,
          unseen: members.length - shown.length,
          // The number of the first that can be seen.
          first: members.indexOf(node),
          // Classes that only some of them have.
          kinds: [...new Set(shown.flatMap((other) => classes(other).filter(isLasting)))]
            .map((name) => ['.' + CSS.escape(name), shown.filter((other) => other.classList.contains(name)).length])
            .filter(([, count]) => count < shown.length)
            .slice(0, 4),
          others: others.map((other) => cut(other.innerText.trim())),
        };
        const at = lines.length;
        if (!add(line)) return;
        walk(node, { root: node, prefix: '', known: new Map() }, depth + 1, at);
      }
    }
  };

  const start = { root: root || this.getRootNode(), prefix: '', known: new Map() };
  walk(this, start, 0, null);
  return { lines, hidden, more };
}
