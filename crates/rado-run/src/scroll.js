// Finds what scrolls: the page, or the largest element that does if the page does not. Inside an
// element, that is the element or one in it. Goes to its "end" and returns its height, or only returns that
// with "stay". With "back", goes back a little and returns how far.
function(go) {
  const scrolls = (el) =>
    el.scrollHeight > el.clientHeight + 1 && /auto|scroll|overlay/.test(getComputedStyle(el).overflowY);
  const page = document.scrollingElement || document.documentElement;
  const inside = this && this.nodeType === 1 ? this : null;
  let target = page;
  if (inside || page.scrollHeight <= innerHeight + 1) {
    const size = (el) => el.clientWidth * el.clientHeight;
    const all = [...(inside ? [inside] : []), ...(inside || document).querySelectorAll('*')];
    const found = all.filter((el) => el !== page && scrolls(el));
    if (found.length) target = found.reduce((a, b) => (size(b) > size(a) ? b : a));
  }
  const height = target.scrollHeight;
  if (go === 'back') {
    const from = target.scrollTop;
    target.scrollBy({ top: -2 * target.clientHeight, behavior: 'instant' });
    return from - target.scrollTop;
  }
  if (go === 'end') target.scrollTo({ top: height, behavior: 'instant' });
  return height;
}
