(chosen) => {
    let field = document.activeElement;
    while (field?.shadowRoot?.activeElement) field = field.shadowRoot.activeElement;
    if (chosen === null || !field?.matches('select, input')) return;
    // Past what a framework put before it, as when Chrome sets it.
    const [type, name] = field.tagName === 'SELECT' ? [HTMLSelectElement, 'selectedIndex'] : [HTMLInputElement, 'value'];
    if (field[name] === chosen) return;
    Object.getOwnPropertyDescriptor(type.prototype, name).set.call(field, chosen);
    for (const event of ['input', 'change']) field.dispatchEvent(new Event(event, { bubbles: true, composed: event === 'input' }));
}
