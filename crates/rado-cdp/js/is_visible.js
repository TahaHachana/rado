function() {
    // Without a box, or in what is folded away, such as a closed <details>, which still has one.
    if (!this.checkVisibility()) return false;
    var style = window.getComputedStyle(this);
    if (style.visibility === 'hidden') return false;
    if (parseFloat(style.opacity) === 0) return false;
    var r = this.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
}
