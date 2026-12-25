// How far the element moves and grows while the page is drawn for 50 ms. Animations stand still
// between two frames, however long that takes on a busy computer.
function() {
    var self = this;
    var r1 = this.getBoundingClientRect();
    return new Promise(function(resolve) {
        function measure() {
            var r2 = self.getBoundingClientRect();
            resolve(Math.abs(r1.x-r2.x) + Math.abs(r1.y-r2.y) +
                    Math.abs(r1.width-r2.width) + Math.abs(r1.height-r2.height));
        }
        var first;
        requestAnimationFrame(function drawn(now) {
            if (first === undefined) first = now;
            if (now - first >= 50) measure();
            else requestAnimationFrame(drawn);
        });
        // A page that is hidden is never drawn.
        setTimeout(measure, 1000);
    });
}
