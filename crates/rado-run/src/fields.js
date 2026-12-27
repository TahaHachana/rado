  // Proposes what to read from items that are alike, for `pick.js` (EDT-5). Needs `selectors.js`.
  const readText = (node) => (node.innerText ?? node.textContent).trim();
  // Names that say how something looks, not what it is.
  const isLook = (name) => /^(text|m[trblxy]?|p[trblxy]?|col|row|flex|grid|font|bg|w|h|d|float|pull|align|border|rounded|btn|items?|justify)(-|$)/.test(name);

  // Whether texts are numbers, and what stands before their decimals.
  const numbers = (texts) => {
    const parts = texts.map((text) => text.match(/^([^\d.,+-]*)([+-]?[^\d.,+-]*)(\d[\d.,'\s]*?)(\s*[^\d.,'\s]*)$/));
    if (!texts.length || parts.some((part) => !part)) return null;
    // A currency or a unit is no reason against it, but a word is: `Room 12`.
    const around = [...new Set(parts.flatMap(([, before, sign, , after]) => [before + sign.replace(/[+-]/, ''), after]).map((text) => text.trim()).filter(Boolean))];
    if (around.some((text) => !/^(\p{Sc}|[A-Z]{1,3}\p{Sc}|[A-Z]{3}|%|\p{L}{1,3}[²³]?)$/u.test(text)) || around.length > 2) return null;
    const digits = parts.map((part) => part[3].trim());
    if (digits.some((text) => /^0\d/.test(text) || text.replace(/\D/g, '').length > 15 || !/^\d+([.,'\s]\d+)*$/.test(text))) return null;
    const usesComma = /^(de|es|fr|it|pt|nl|da|nb|no|sv|fi|pl|cs|ru|tr|id|el)\b/i.test(document.documentElement.lang);
    // Three digits after the only mark are thousands, unless the page's language says otherwise.
    const marks = new Set(digits.map((text) => {
      const last = text.match(/([.,])(\d+)$/);
      if (!last) return '';
      const isOnly = text.split(last[1]).length === 2;
      if (last[2].length !== 3 || (isOnly && /[.,]/.test(text.replace(last[1], '')))) return last[1];
      if (!isOnly) return last[1] === '.' ? ',' : '.';
      return last[1] === ',' ? (usesComma ? ',' : '.') : usesComma ? ',' : '.';
    }));
    marks.delete('');
    if (marks.size > 1) return null;
    const [mark = '.'] = marks;
    const isWhole = digits.every((text) => !text.includes(mark));
    const isPlain = texts.every((text) => /^[+-]?\d+(\.\d+)?$/.test(text));
    return { type: isWhole ? 'integer' : 'number', mark: isPlain ? null : mark, isMoney: around.some((text) => /\p{Sc}|^[A-Z]{3}$/u.test(text)) };
  };

  // The number in a text that has only one, such as `Price: 49.00 EUR`.
  const numberIn = (text) => {
    // Narrow spaces and those that do not break stand between thousands. A usual one may stand between two numbers.
    const found = text.match(/[+-]?\d+(?:[\u00a0\u2009\u202f]\d{3}(?!\d))+(?:[.,]\d+)?|[+-]?\d(?:[\d.,']*\d)?/g) ?? [];
    const number = found.length === 1 && text.length < 80 ? numbers(found) : null;
    if (!number) return undefined;
    const isMoney = /\p{Sc}|\b[A-Z]{3}\b/u.test(text);
    return { type: isMoney ? 'number' : number.type, clean: [{ number: number.mark ?? '.' }] };
  };

  const headerOf = (node, item) => {
    const cell = node.closest('td');
    const table = cell && item.contains(cell) ? cell.closest('table') : null;
    const row = table?.tHead?.rows[0] ?? [...(table?.rows ?? [])].find((row) => row.querySelector('th') && !row.querySelector('td'));
    const head = row?.cells[cell.cellIndex];
    return head ? squeeze(head.textContent) : '';
  };
  const NAMES = { h1: 'title', h2: 'title', h3: 'title', h4: 'title', h5: 'title', h6: 'title', time: 'date', cite: 'author', img: 'image', a: 'name', p: 'text' };

  const propose = (members) => {
    // The last ones are often of another kind.
    const items = members.length > 60 ? [...members.slice(0, 50), ...members.slice(-10)] : members;
    const fields = [];
    const covered = { text: new Set(), link: new Set(), image: new Set() };
    const find = (item, at) => (at === ':self' ? [item] : [...all(item, at)]);

    // The selector that finds what is meant in the most items.
    const best = (node, item) => {
      if (node === item) return ':self';
      const context = { root: item, known: new Map(), isGeneral: true };
      const tried = [];
      for (const at of ways(node, context)) {
        const counts = items.map((item) => find(item, at).length);
        const one = { at, isPlace: at.includes(':nth-of-type'), isClear: counts.every((n) => n < 2), found: counts.filter((n) => n === 1).length };
        if (!tried.some((other) => other.at === at)) tried.push(one);
        if (tried.length === 8) break;
      }
      tried.sort((a, b) => b.isClear - a.isClear || a.isPlace - b.isPlace || b.found - a.found);
      return tried[0].at;
    };
    const namesOf = (node, item) => {
      const from = (node) => [node.getAttribute('itemprop'), ...classes(node).filter((name) => isLasting(name) && !isLook(name))];
      const parent = node.parentElement;
      const isAlone = node !== item && parent && parent !== item && parent.children.length === 1;
      return [headerOf(node, item), ...(node === item ? [] : from(node)), ...(isAlone ? from(parent) : [])].filter(Boolean);
    };

    // A text that was cut may be whole in the title.
    const textOrTitle = (node, item) => {
      const at = best(node, item);
      const found = items.map((item) => find(item, at)[0]).filter(Boolean);
      const isCut = found.some((node) => /(\.\.\.|…)$/.test(readText(node)) && node.title.length > readText(node).length);
      if (!isCut || !found.every((node) => node.title)) return { value: readText };
      return { get: 'attr:title', value: (node) => node.title };
    };

    const add = (node, item, kind, { get, value, names, isMixed }) => {
      if (covered[kind].has(node) || fields.length >= 40) return;
      const at = best(node, item);
      const found = items.map((item) => find(item, at)[0]);
      for (const other of found) if (other) covered[kind].add(other);
      const values = found.map((other) => (other ? value(other) : null));
      const given = values.filter((value) => value !== null && value !== '');
      // Pictures often lead where the title does.
      const isSame = kind === 'link' && fields.some((field) => field.type === 'url' && field.everything === values.join('\n'));
      const number = kind === 'text' && !get ? numbers(given) : null;
      const isMissing = values.some((value) => value === null) || (number && given.length < values.length);
      fields.push({
        names: number?.isMoney ? [...names.slice(0, -1), 'price'] : names,
        at,
        get,
        type: kind === 'text' ? (number?.type ?? 'string') : 'url',
        clean: number && (number.mark || given.length < values.length) ? [{ number: number.mark ?? '.' }] : undefined,
        optional: isMissing || undefined,
        everything: values.join('\n'),
        // What is the same everywhere is seldom wanted, such as `Read more`.
        keep: !isMixed && !isSame && given.length > 0 && !(items.length > 1 && given.length > 1 && new Set(given).size === 1),
        values: values.slice(0, 3).map((value) => (value === null ? null : cut(value).slice(0, 200))),
      });
    };

    // Texts that there can be any number of, such as tags. They may stand beside a label.
    const addList = (holder, item) => {
      if (!holder.children.length || holder.shadowRoot) return false;
      const kids = (holder) => [...holder.children].filter((node) => !SKIP.has(node.localName));
      const nameIn = (node) => classes(node).find(isLasting);
      const look = (node) => node.localName + '.' + (nameIn(node) ?? '');
      const at = best(holder, item);
      const holders = items.map((item) => find(item, at)[0]);
      const each = holders.map((holder) => (holder ? kids(holder) : []));
      let isFound = false;
      for (const wanted of new Set(each.flat().map(look))) {
        const lists = each.map((kids) => kids.filter((node) => look(node) === wanted));
        const inner = lists.flat();
        const [first] = inner;
        const [tag, name] = [first.localName, nameIn(first)];
        const most = Math.max(...lists.map((list) => list.length));
        const isSure = tag === 'li' || lists.some((list) => list.length !== most);
        // Without a class, they could be anything among others.
        const isApart = name || (each.flat().length === inner.length && !ownText(holder));
        if (most < 2 || !isSure || !isApart || SINGLE.has(tag) || tag === 'img' || !inner.every(isSimple)) continue;
        for (const node of inner) covered.text.add(node), covered.link.add(node);
        isFound = true;
        const css = CSS.escape(tag) + (name ? '.' + CSS.escape(name) : '');
        fields.push({
          names: [...namesOf(holder, item), ...namesOf(first, item), 'list'],
          at: `${at === ':self' ? '' : at + ' '}> ${css}`,
          all: true,
          type: 'list',
          optional: lists.some((list) => !list.length) || undefined,
          keep: true,
          values: lists.slice(0, 3).map((list, i) => (holders[i] ? list.map(readText).join(', ').slice(0, 200) : null)),
        });
      }
      // The text around them says no more.
      if (isFound) for (const holder of holders) if (holder) covered.text.add(holder);
      return isFound;
    };

    const visit = (node, item) => {
      const tag = node.localName;
      if (SKIP.has(tag) || /^(button|input|select|textarea|iframe|frame)$/.test(tag) || isGone(node)) return;
      const names = namesOf(node, item);
      if (tag === 'img') {
        const isLater = !node.getAttribute('src') || node.getAttribute('src').startsWith('data:');
        const get = isLater && node.dataset.src ? 'data-src' : 'src';
        const value = (node) => { const at = node.getAttribute(get); return at ? new URL(at, document.baseURI).href : null; };
        return add(node, item, 'image', { get: `attr:${get}`, value, names: ['image'] });
      }
      const href = tag === 'a' && node.getAttribute('href');
      const isLink = href && !/^(#|javascript:|mailto:|tel:)/i.test(href);
      if (!covered.text.has(node)) {
        if (tag === 'time' && node.dateTime) {
          add(node, item, 'text', { get: 'attr:datetime', value: (node) => node.getAttribute('datetime'), names: [...names, 'date'] });
          return;
        }
        if (node !== item) addList(node, item);
        const isText = !node.children.length || isSimple(node);
        if (!covered.text.has(node) && (isText || ownText(node)) && (readText(node) || (tag === 'td' && !node.children.length))) {
          add(node, item, 'text', { ...textOrTitle(node, item), names: [...names, NAMES[tag] ?? 'text'], isMixed: !isText });
        }
      }
      if (isLink) add(node, item, 'link', { get: 'attr:href', value: (node) => (node.hasAttribute('href') ? node.href : null), names: ['link'] });
      if (isSimple(node)) return;
      for (const child of node.children) visit(child, item);
    };
    for (const item of items) visit(item, item);
    // What only some have can be anywhere among many.
    const others = members.slice(0, 2000).filter((item) => !items.includes(item));
    const lacks = ({ at, clean, type }, item) => {
      const found = find(item, at)[0];
      return !found || (clean || /^(integer|number)$/.test(type) ? !/\d/.test(readText(found)) : false);
    };
    for (const field of fields) if (!field.optional && !field.all && others.some((item) => lacks(field, item))) field.optional = true;
    return fields.map(({ everything, ...field }) => field);
  };
