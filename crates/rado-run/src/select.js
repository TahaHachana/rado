// Finds what one segment of a selector matches, starting from `this`: a document, a shadow root
// or an element. Returns an array of at most `limit` elements with a `total`, or a string saying
// what is wrong with the selector. With `enter`, returns what the elements hold instead: shadow
// roots, and iframes as they are.
function(segment, enter, limit) {
  /* QUERY */
  let found;
  try {
    found = query(this, segment);
  } catch (e) {
    if (e instanceof Problem) return e.message;
    throw e;
  }
  if (enter) {
    found = found
      .map((node) => node.shadowRoot || (/^(iframe|frame|object)$/i.test(node.tagName) ? node : null))
      .filter(Boolean);
  }
  const result = found.slice(0, limit);
  result.total = found.length;
  return result;
}
