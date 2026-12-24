// Reads values from the elements that `fields` select, starting from `this`: a document, a shadow
// root or an element. Each field has `selectors` to try in order, or none for `this` itself; what
// to `get`, with a `name` for attributes and styles; and whether to read `all`. Returns for each
// the index of the `selector` that matched, how many it matched (`total`), the `values`, null
// where the element has none, and the `base` for relative URLs; or the `problem` with a selector.
function(fields) {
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
  return fields.map(({ selectors, get, name, all }) => {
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
    const read = getters[get];
    const wanted = all ? found : found.slice(0, 1);
    return {
      selector: Math.min(selector, (selectors || [0]).length - 1),
      total: found.length,
      values: read ? wanted.map((node) => read(node, name)) : [],
      base: doc.baseURI,
    };
  });
}
