(text) => {
    let field = document.activeElement ?? document.body;
    while (field?.shadowRoot?.activeElement) field = field.shadowRoot.activeElement;
    if (!field) return true;
    const clipboardData = new DataTransfer();
    clipboardData.setData('text/plain', text);
    const options = { bubbles: true, cancelable: true, composed: true, clipboardData };
    return !field.dispatchEvent(new ClipboardEvent('paste', options));
}
