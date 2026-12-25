() => {
    let field = document.activeElement;
    while (field?.shadowRoot?.activeElement) field = field.shadowRoot.activeElement;
    if (!field?.matches('select:open, input:open')) return null;
    // One with a look of its own is drawn in the page.
    if (getComputedStyle(field).appearance === 'base-select') return null;
    const { left, top, right, bottom } = field.getBoundingClientRect();
    const box = [left, top, right, bottom];
    if (field.tagName === 'INPUT') {
        const { type: kind, value, min, max, step } = field;
        // Suggestions for a text need no answer: it can be typed.
        return /^(color|date|datetime-local|month|time|week)$/.test(kind) ? { kind, box, value, min, max, step } : null;
    }
    const options = [...field.options].map((option) => {
        const group = option.closest('optgroup');
        return {
            text: option.label,
            group: group?.label ?? null,
            disabled: option.disabled || Boolean(group?.disabled),
            selected: option.selected,
            hidden: getComputedStyle(option).display === 'none',
        };
    });
    return { kind: 'list', box, options };
}
