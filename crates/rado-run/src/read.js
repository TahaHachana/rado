// Reads values from the elements that `fields` select, starting from `this`: a document, a shadow
// root or an element. Each field has `selectors` to try in order, or none for `this` itself; what
// to `get`, with a `name` for attributes and styles; and whether to read `all`. Returns for each
// the index of the `selector` that matched, how many it matched (`total`), the `values`, null
// where the element has none, and the `base` for relative URLs; or the `problem` with a selector.
// A range ends before the first element after it that `until` selects, or that is one of `ends`.
function(fields, ...ends) {
  /* QUERY */
  const doc = this.ownerDocument || this;
  const getters = {
    // Elements that are not HTML, such as SVG, have no innerText.
    text: (node) => (node.innerText ?? node.textContent).trim(),
    html: (node) => node.innerHTML,
    value: (node) => (typeof node.value === 'string' ? node.value : null),
    attr: (node, name) => node.getAttribute(name),
    css: (node, name) => getComputedStyle(node).getPropertyValue(name).trim() || null,
  };
  /* TEXTS */
  const isAfter = (node, start) => {
    const place = start.compareDocumentPosition(node);
    return Boolean(place & 4) && !(place & 17);
  };
  return fields.map(({ selectors, get, name, all, until }) => {
    let found = [];
    let selector = 0;
    if (selectors) {
      for (; selector < selectors.length; selector++) {
        const { page, segment } = selectors[selector];
        try {
          found = query(page ? doc : this, segment);
        } catch (e) {
          if (e instanceof Problem) return { selector, problem: e.message };
          throw e;
        }
        if (found.length) break;
      }
    } else {
      found = [this.nodeType === 9 ? this.documentElement : this].filter(Boolean);
    }
    const wanted = all ? found : found.slice(0, 1);
    let read = getters[get];
    if (get === 'range') {
      let lists = [ends];
      try {
        if (until) lists = until.map(({ page, segment }) => query(page ? doc : this, segment));
      } catch (e) {
        if (e instanceof Problem) return { selector: 0, problem: e.message };
        throw e;
      }
      read = (start) => {
        for (const list of lists) {
          const end = list.find((node) => isAfter(node, start));
          if (end) return textBetween(start, end);
        }
        return null;
      };
    }
    return {
      selector: Math.min(selector, (selectors || [0]).length - 1),
      total: found.length,
      values:
        get === 'text_nodes'
          ? wanted.flatMap(textsIn)
          : read
            ? wanted.map((node) => read(node, name))
            : [],
      base: doc.baseURI,
    };
  });
}
