(name) => {
    let field = document.activeElement;
    while (field?.shadowRoot?.activeElement) field = field.shadowRoot.activeElement;
    // What is in a password field cannot be copied in Chrome either.
    if (field?.type === 'password') return '';
    // Null in fields such as those for numbers.
    const [start, end] = [field?.selectionStart, field?.selectionEnd];
    const isText = typeof start === 'number' && typeof field.value === 'string';
    let taken = isText ? field.value.slice(start, end) : String(getSelection());
    // The page may give something else. This hears of it last.
    const listen = (event) => {
        if (event.defaultPrevented) taken = event.clipboardData?.getData('text/plain') ?? '';
    };
    addEventListener(name, listen);
    document.execCommand(name);
    removeEventListener(name, listen);
    return taken;
}
