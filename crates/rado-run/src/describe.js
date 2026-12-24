// Describes an element. Shows where it is for `show` milliseconds, without changing the document.
// The `isFirst` of those that were found ends the outlines of what was found before.
function(show, isFirst) {
  const cut = (text) => (text.length > 5000 ? text.slice(0, 5000) + '...' : text);
  const id = 'rado-outline';
  if (show && isFirst) for (const old of this.ownerDocument.getAnimations()) if (old.id === id) old.cancel();
  if (show) this.animate?.([{ outline: '3px solid #e60073' }, { outline: '3px solid #e60073' }], { duration: show, id });
  return { html: cut(this.outerHTML ?? ''), text: cut((this.innerText ?? this.textContent ?? '').trim()) };
}
