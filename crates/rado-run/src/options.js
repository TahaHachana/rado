// The options of `this`, a <select>, that can be chosen: the place, text and value of each. Given one
// of them, chooses it instead, and returns null, or the options when it is gone. A string when this is
// not a <select>.
function(place, text, value) {
  if (!this.options) return 'not a select';
  const isOff = (option) => option.disabled || option.closest('optgroup')?.disabled;
  const usable = [...this.options]
    .map((option, i) => ({ option, about: [i, option.label.replace(/\s+/g, ' ').trim(), option.value] }))
    .filter(({ option }) => option.value !== '' && !isOff(option));
  if (place === null) return usable.map(({ about }) => about);
  const same = usable.filter(({ about }) => about[1] === text && about[2] === value);
  // Two can be alike.
  const chosen = same.find(({ about }) => about[0] === place) || same[0];
  if (!chosen) return usable.map(({ about }) => about);
  if (this.multiple) for (const option of this.options) option.selected = false;
  chosen.option.selected = true;
  this.dispatchEvent(new Event('input', { bubbles: true }));
  this.dispatchEvent(new Event('change', { bubbles: true }));
  return null;
}
