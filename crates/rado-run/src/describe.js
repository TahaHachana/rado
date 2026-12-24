// Describes an element. Shows where it is for `show` milliseconds, without changing the document.
function(show) {
  const cut = (text) => (text.length > 5000 ? text.slice(0, 5000) + '...' : text);
  if (show) this.animate?.([{ outline: '3px solid #e60073' }, { outline: '3px solid #e60073' }], show);
  return { html: cut(this.outerHTML ?? ''), text: cut((this.innerText ?? this.textContent ?? '').trim()) };
}
