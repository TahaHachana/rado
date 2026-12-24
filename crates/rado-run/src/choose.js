// Chooses the option of `this`, a <select>, whose value or label is `wanted`; with `closest`, the
// most similar one when none is. Returns null when done, the labels when no option fits, or a
// string when this is not a <select>.
function(wanted, closest) {
  if (!this.options) return 'not a select';
  const options = [...this.options];
  const label = (option) => option.label.replace(/\s+/g, ' ').trim();
  let chosen = options.find((o) => o.value === wanted) || options.find((o) => label(o) === wanted.trim());
  if (!chosen && closest) {
    const plain = (text) => text.toLowerCase().replace(/\s+/g, ' ').trim();
    // How many letters to add, remove or change to get from one text to the other.
    const distance = (a, b) => {
      let row = [...Array(b.length + 1).keys()];
      for (let i = 1; i <= a.length; i++) {
        const next = [i];
        for (let j = 1; j <= b.length; j++) {
          next[j] = Math.min(next[j - 1] + 1, row[j] + 1, row[j - 1] + (a[i - 1] !== b[j - 1]));
        }
        row = next;
      }
      return row[b.length];
    };
    const target = plain(wanted);
    const difference = (text) => {
      if (!text) return 1;
      const share = distance(target, text) / Math.max(target.length, text.length);
      // "Large" is meant by "Large (in stock)" more than a word of the same length is.
      return target && (text.includes(target) || target.includes(text)) ? share / 10 : share;
    };
    let least = 1;
    for (const option of options) {
      const by = Math.min(difference(plain(label(option))), difference(plain(option.value)));
      if (by < least) [least, chosen] = [by, option];
    }
  }
  if (!chosen) return options.map(label);
  if (this.multiple) for (const option of options) option.selected = false;
  chosen.selected = true;
  this.dispatchEvent(new Event('input', { bubbles: true }));
  this.dispatchEvent(new Event('change', { bubbles: true }));
  return null;
}
