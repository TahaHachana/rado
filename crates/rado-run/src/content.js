// The HTML of the document `this`, and the `rest` of what it shows: the values of fields, and what
// is in shadow roots.
function() {
  const rest = [];
  const walk = (root) => {
    for (const element of root.querySelectorAll('*')) {
      if (typeof element.value === 'string' && element.value) rest.push(element.value);
      if (element.shadowRoot) {
        rest.push(element.shadowRoot.innerHTML);
        walk(element.shadowRoot);
      }
    }
  };
  walk(this);
  const doctype = this.doctype ? `<!DOCTYPE ${this.doctype.name}>\n` : '';
  return { html: doctype + (this.documentElement?.outerHTML ?? ''), rest };
}
