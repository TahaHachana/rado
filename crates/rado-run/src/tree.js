// Lists what can be seen in `this`, an element, with selectors that work from `root`: an element,
// or without one the document or shadow root that holds it. Every selector was tried, and matches
// only what it is given for. Stops after `limit` lines.
function(limit, root) {
  const SKIP = new Set('script style noscript template head svg math link meta base br hr wbr param source track'.split(' '));
  // Parts of a text, when they have no attributes.
  const FORMAT = new Set('b i em strong br small sup sub u s mark code wbr abbr span font'.split(' '));
  const PARTS = new Set('main nav header footer aside form fieldset table dialog'.split(' '));
  // Elements that are items even without a class.
  const ITEMS = new Set('li tr article'.split(' '));
  // Elements that differ in meaning, however alike they look.
  const SINGLE = new Set('h1 h2 h3 h4 h5 h6 td th dt dd label input select textarea thead tbody tfoot'.split(' '));
  const TESTING = ['data-testid', 'data-test-id', 'data-test', 'data-qa', 'data-cy'];

  const lines = [];
  let hidden = 0;
  let more = false;

  const squeeze = (text) => text.replace(/\s+/g, ' ').trim();
  // Whether a value can be put in quotes as it is. `${` would be a reference.
  const isPlain = (value) => value && value.length <= 60 && value === squeeze(value) && !/['"\\`]|\$\{/.test(value);
  // Whether a name looks made by a person, for good, and not by a program or for a moment.
  const isLasting = (name) =>
    !/\d{3}|^(css|sc|jss|jsx|svelte|emotion|ember|react|radix|headlessui)-|^_|__\w*\d\w*$|--?[a-z]*\d+[a-z]+\w*$|^:r/i.test(name) &&
    !/^(is-|has-)?(active|selected|current|open|opened|closed|hover|focus|focused|visible|hidden|first|last|odd|even|loaded|loading|disabled)$/i.test(name) &&
    !/[a-z][A-Z]\w*\d|\d\w*[a-z][A-Z]/.test(name) &&
    // Such as `Button__wfsCbG`.
    !/(_|-)[A-Za-z0-9]+[A-Z][A-Za-z0-9]*$/.test(name.slice(-8)) &&
    !/__(?=[A-Za-z]*[A-Z])[A-Za-z]{5,7}$/.test(name);
  const classes = (node) => [...node.classList].filter((name) => isPlain(name));
  const attribute = (name, value) => `[${name}='${value}']`;
  const idOf = (id) => (CSS.escape(id) === id ? '#' + id : attribute('id', id));

  // What describes an element by itself, best first: `{ css, text, next }`. With `text`, only those
  // with that text; with `next`, the element after it.
  const described = new Map();
  const describe = (node) => {
    if (described.has(node)) return described.get(node);
    const tag = CSS.escape(node.localName);
    const lasting = [], other = [], texts = [];
    const get = (name) => {
      const value = node.getAttribute(name);
      return isPlain(value) ? value : null;
    };
    if (get('id')) (isLasting(node.id) ? lasting : other).push(idOf(node.id));
    for (const name of TESTING) if (get(name)) lasting.push(attribute(name, get(name)));
    for (const name of ['name', 'itemprop', 'role', 'aria-label', 'placeholder', 'rel']) {
      if (get(name)) lasting.push(tag + attribute(name, get(name)));
    }
    if (tag === 'input' && get('type')) lasting.push(tag + attribute('type', get('type')));
    if (tag === 'h1' || PARTS.has(tag)) lasting.push(tag);
    const names = classes(node).map((name) => [isLasting(name), '.' + CSS.escape(name)]);
    const good = names.filter(([lasts]) => lasts).map(([, css]) => css).slice(0, 4);
    lasting.push(...good.map((css) => tag + css));
    good.forEach((a, i) => good.slice(i + 1).forEach((b) => lasting.push(tag + a + b)));
    lasting.push(tag);
    other.push(...names.filter(([lasts]) => !lasts).map(([, css]) => tag + css).slice(0, 4));
    const text = squeeze(node.textContent.slice(0, 500));
    if (/^(a|button|summary|label|th|dt|h[2-6])$/.test(tag) && isPlain(text)) texts.push({ css: tag, text });
    const before = node.previousElementSibling;
    if (/^(td|dd)$/.test(tag) && before && /^(th|dt|td)$/.test(before.localName)) {
      const label = squeeze(before.textContent.slice(0, 500));
      if (isPlain(label)) texts.push({ css: before.localName, text: label, next: true });
    }
    // That of a link to the next page is another on each page.
    if (tag === 'a' && get('href')) other.push(tag + attribute('href', get('href')));
    const result = { tag, lasting: lasting.map((css) => ({ css })), texts, other: other.map((css) => ({ css })) };
    described.set(node, result);
    return result;
  };

  const all = (from, css) => {
    try {
      return from.querySelectorAll(from.nodeType === 1 ? ':scope ' + css : css);
    } catch {
      return [];
    }
  };
  // Whether a description, after `before`, is only that of `node`.
  const isOnly = (from, before, one, node) => {
    let found = all(from, before + one.css);
    if (one.text !== undefined) {
      const wanted = one.text.toLowerCase();
      found = [...found].filter((other) => squeeze(other.textContent).toLowerCase() === wanted);
    }
    return found.length === 1 && (one.next ? found[0].nextElementSibling : found[0]) === node;
  };
  const write = (before, one) =>
    before + one.css + (one.text === undefined ? '' : `:text_is('${one.text}')`) + (one.next ? ':next' : '');

  // A selector for only `node`, from the root of `context`.
  const select = (node, context) => {
    if (node === context.root) return ':self';
    if (!context.known.has(node)) context.known.set(node, choose(node, context));
    return context.known.get(node);
  };
  const choose = (node, context) => {
    const { root } = context;
    const { tag, lasting, texts, other } = describe(node);
    const first = (ones) => ones.find((one) => isOnly(root, '', one, node));
    let one = first(lasting) || (/^(a|button|td|dd)$/.test(tag) && first(texts));
    if (one) return write('', one);
    const tries = [...lasting.slice(0, 5), { css: tag }];
    let above = node.parentElement;
    for (let i = 0; i < 8 && above && above !== root && above.localName !== 'body'; i++) {
      for (const outer of describe(above).lasting.slice(0, 5)) {
        for (const combinator of i === 0 ? [' > ', ' '] : [' ']) {
          one = tries.find((one) => isOnly(root, outer.css + combinator, one, node));
          if (one) return write(outer.css + combinator, one);
        }
      }
      above = above.parentElement;
    }
    one = first(texts) || first(other);
    if (one) return write('', one);
    // Where it is, as the last resort.
    const parent = node.parentElement;
    const alike = parent || node.parentNode ? [...(parent || node.parentNode).children].filter((n) => n.localName === node.localName) : [node];
    const place = alike.length > 1 ? `${tag}:nth-of-type(${alike.indexOf(node) + 1})` : tag;
    if (!parent) return place + ':not(* > *)';
    return (parent === root ? '' : select(parent, context) + ' ') + '> ' + place;
  };

  // A selector for exactly `members`, children of `parent`. None if there is no good one.
  const selectAll = (members, parent, context) => {
    const { root } = context;
    const wanted = new Set(members);
    const isAll = (found) => found.length === wanted.size && [...found].every((node) => wanted.has(node));
    const tag = CSS.escape(members[0].localName);
    const shared = (list) => list.filter((name) => members.every((node) => node.classList.contains(name)));
    const names = shared(classes(members[0]));
    const css = (name) => `${tag}.${CSS.escape(name)}`;
    const children = new Set([...members[0].children].map((node) => CSS.escape(node.localName)));
    const named = names.filter(isLasting).map(css);
    const ones = [
      ...named,
      tag,
      ...[...children].map((child) => `${tag}:has(> ${child})`),
      ...names.filter((name) => !isLasting(name)).map(css),
    ];
    const inside = parent && parent !== root ? describe(parent).lasting.slice(0, 5).map((one) => one.css + ' > ') : [];
    for (const one of ones) {
      if (named.includes(one) && isAll(all(root, one))) return one;
      const before = inside.find((before) => isAll(all(root, before + one)));
      if (before) return before + one;
      if (parent && isAll(all(parent, '> ' + one))) {
        return (parent === root ? '' : select(parent, context) + ' ') + '> ' + one;
      }
    }
    return ones.find((one) => isAll(all(root, one)));
  };

  // What is in an element, to tell whether two are alike.
  const shape = (node) => {
    const found = new Set();
    for (const inner of [...node.querySelectorAll('*')].slice(0, 100)) {
      if (!FORMAT.has(inner.localName) || inner.classList.length) found.add(inner.localName + '.' + (inner.classList[0] || ''));
    }
    return found;
  };
  const areAlike = (a, b) => {
    if (!a.size || !b.size) return a.size === b.size;
    return [...a].filter((name) => b.has(name)).length >= Math.max(a.size, b.size) / 2;
  };
  const control = (node) => node.querySelector('input:not([type=hidden]), select, textarea');
  const controlName = (node) => {
    const found = control(node);
    return found && (found.name || found.id);
  };
  // Whether it leads to the next page. It is often among the numbers of the pages, but no such item.
  const isNext = (node) => {
    const text = squeeze(node.textContent.slice(0, 200));
    const link = node.matches('a, button') ? node : node.querySelector('a, button');
    return !!link && text.length <= 30 && (link.rel === 'next' || /^(next|older)\b|[›»→]$/i.test(text));
  };
  // The children that repeat, in lists of two or more.
  const repeats = (nodes) => {
    const groups = [];
    for (const node of nodes) {
      const tag = node.localName;
      if (SKIP.has(tag) || SINGLE.has(tag) || isNext(node)) continue;
      const names = classes(node).filter(isLasting);
      const looks = shape(node);
      const group = groups.find(
        (group) =>
          group.tag === tag &&
          (ITEMS.has(tag) || (names.length ? names.some((name) => group.names.has(name)) : !group.names.size)) &&
          areAlike(group.looks, looks),
      );
      if (group) group.members.push(node);
      else if (groups.length < 30) groups.push({ tag, names: new Set(names), looks, members: [node] });
    }
    return groups.filter(({ tag, names, members }) => {
      if (members.length < (ITEMS.has(tag) || names.size ? 2 : 3)) return false;
      if (tag === 'p' && !names.size) return false;
      // The fields of a form are not items.
      const fields = members.slice(0, 2).map(controlName);
      return !(members.length <= 30 && fields[0] && fields[0] !== fields[1]);
    });
  };

  const isShown = (node) =>
    node.checkVisibility({ opacityProperty: true, visibilityProperty: true }) || getComputedStyle(node).display === 'contents';
  // Whether nothing in it can be seen either.
  const isGone = (node) => {
    if (isShown(node)) return false;
    const style = getComputedStyle(node);
    return style.visibility === 'visible' || style.display === 'none' || style.opacity === '0';
  };
  const ownText = (node) =>
    [...node.childNodes].filter((child) => child.nodeType === 3).map((child) => child.data.trim()).filter(Boolean).join(' ');
  // Whether it is one text. Parts with nothing between them are more likely several.
  const isSimple = (node) =>
    !node.shadowRoot && (node.children.length < 2 || ownText(node)) && [...node.querySelectorAll('*')].every((inner) => FORMAT.has(inner.localName) && !inner.attributes.length);
  const cut = (text) => (text.length > 2000 ? text.slice(0, 2000) + '...' : text);
  const textOf = (node) => {
    if (!node.children.length) return cut(node.textContent.trim());
    if (isSimple(node)) return cut(node.innerText.trim());
    return cut(ownText(node));
  };

  const add = (line) => {
    if (lines.length >= limit) {
      more = true;
      return false;
    }
    lines.push(line);
    return true;
  };

  // What an element is, or nothing if it only holds others.
  const read = (node) => {
    const tag = node.localName;
    const role = node.getAttribute('role');
    const get = (name) => cut(node.getAttribute(name) || '');
    const name = () => textOf(node) || (node.children.length ? '' : get('title')) || get('aria-label');
    if (tag === 'a' && node.hasAttribute('href')) return { kind: 'link', text: name(), to: get('href') };
    if (tag === 'input' && /^(submit|button|reset|image)$/.test(node.type)) {
      return { kind: 'button', text: cut(node.value) || get('alt') || get('aria-label') };
    }
    if (tag === 'button' || tag === 'summary' || role === 'button') return { kind: 'button', text: name() };
    if (/^(input|select|textarea)$/.test(tag)) {
      const label = node.labels?.[0] ? textOf(node.labels[0]) : '';
      const line = { kind: tag === 'input' ? node.type : tag, text: label || get('aria-label') || get('placeholder') };
      if (tag === 'select') line.options = [...node.options].map((option) => cut(option.label));
      if (/^(checkbox|radio)$/.test(node.type)) line.checked = node.checked;
      else if (node.type !== 'password') line.value = tag === 'select' ? cut(node.selectedOptions[0]?.label || '') : cut(node.value);
      return line;
    }
    if (tag === 'img') return { kind: 'image', text: get('alt'), to: get('src') };
    if (tag === 'iframe' || tag === 'frame') return { kind: 'iframe', text: get('title'), to: get('src') };
    if (tag === 'label' && node.control && isShown(node.control)) return null;
    const text = textOf(node) || (/^h[1-6]$/.test(tag) ? cut(node.innerText.trim()) : '');
    if (text) return { kind: tag, text, ...(tag === 'time' && { to: get('datetime') }) };
    if (node.shadowRoot || PARTS.has(tag)) return { kind: tag, text: get('aria-label'), part: true };
    return null;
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
