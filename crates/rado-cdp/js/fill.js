function(value) {
    this.focus();
    // A contenteditable element has no value to set: select its contents, and the caller
    // replaces them through the keyboard, which fires the page's own input events.
    if (this.isContentEditable) {
        var range = document.createRange();
        range.selectNodeContents(this);
        var selection = window.getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
        return 'editable';
    }
    // A framework such as React puts a setter of its own on the element, to tell its changes from
    // a person's. The one of the element's class is what typing goes through.
    var own = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(this), 'value');
    if (own && own.set) own.set.call(this, value);
    else this.value = value;
    this.dispatchEvent(new Event('input', { bubbles: true }));
    this.dispatchEvent(new Event('change', { bubbles: true }));
    return 'value';
}
