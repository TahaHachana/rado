// Where the mouse can reach this element: `{ x, y }` in its frame, with `covering` naming what
// is in the way when nothing can.
function() {
    var self = this;
    // Hit-test in the element's own tree: from the document, a shadow child is hidden
    // behind its host.
    var root = this.getRootNode();
    if (!root.elementFromPoint) root = document;
    function center(r) { return { x: r.x + r.width / 2, y: r.y + r.height / 2 }; }
    function reaches(top) {
        if (!top) return false;
        if (self.contains(top)) return true;
        // A label and its control pass clicks to each other.
        var label = top.closest('label');
        if (label && label.control === self) return true;
        return !!top.labels && Array.from(top.labels).includes(self);
    }
    var first = center(this.getBoundingClientRect());
    // The center of a link that wraps over two lines can lie outside the link.
    var points = [first].concat(Array.from(this.getClientRects(), center));
    for (var point of points) {
        if (reaches(root.elementFromPoint(point.x, point.y))) return point;
    }
    var top = root.elementFromPoint(first.x, first.y);
    var covering = 'unknown';
    if (top) {
        covering = top.tagName.toLowerCase();
        if (top.id) covering += '#' + top.id;
        else if (top.className && typeof top.className === 'string') {
            var classes = top.className.trim().split(/\s+/).slice(0, 2).join('.');
            if (classes) covering += '.' + classes;
        }
    }
    return { x: first.x, y: first.y, covering: covering };
}
