// Moves steps by dragging them in the list (EDT-3). The graph has its own way, since steps have places there.

const $ = (id) => document.getElementById(id);

/** How far to drag before it counts, how much deeper each level is, and how near the edge the list scrolls. */
const [FAR, DEEPER, EDGE] = [5, 18, 30];

export class ListDrag {
  /** `isOn` says whether the list shows, and `move` moves a step before or after another. */
  constructor({ isOn, move }) {
    const list = $("tree");
    this.rows = [];
    list.addEventListener("pointerdown", (event) => {
      const item = event.target.closest("[role=treeitem]");
      const row = this.rows[[...list.children].indexOf(item)];
      // A finger scrolls.
      if (!isOn() || event.button !== 0 || event.pointerType === "touch" || !row?.step || event.target.closest(".fold, .break")) return;
      this.drag = { item, row, x: event.clientX, y: event.clientY };
    });
    list.addEventListener("pointermove", (event) => {
      const { drag } = this;
      if (!drag) return;
      // It was let go elsewhere.
      if (!event.buttons) return this.drop();
      if (!drag.isMoving) {
        if (Math.hypot(event.clientX - drag.x, event.clientY - drag.y) < FAR) return;
        // Not before, or it would be no click any more.
        list.setPointerCapture(event.pointerId);
        drag.isMoving = true;
        drag.item.classList.add("dragged");
        list.classList.add("dragging");
      }
      const view = $("steps");
      const box = view.getBoundingClientRect();
      if (event.clientY < box.top + EDGE) view.scrollTop -= 12;
      else if (event.clientY > box.bottom - EDGE) view.scrollTop += 12;
      drag.to = this.placeAt(event);
      this.showPlace(drag.to);
    });
    list.addEventListener("pointerup", () => {
      const { row, to, isMoving } = this.drag ?? {};
      this.drop();
      if (isMoving && to) move(row, to.row, to.isAfter);
    });
    list.addEventListener("pointercancel", () => this.drop());
    document.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" || !this.drag?.isMoving) return;
      event.stopPropagation();
      this.drop();
    }, true);
  }

  /** The rows that show, in the order of their elements. */
  show(rows) {
    // What is dragged may be gone.
    this.drop();
    this.rows = rows;
  }

  /** Where a step would go that is let go here: before or after a row, with the line and the depth to show it. */
  placeAt({ clientX, clientY }) {
    const items = [...$("tree").children];
    const boxes = items.map((item) => item.getBoundingClientRect());
    let at = boxes.findIndex((box) => clientY < box.bottom);
    if (at < 0) at = items.length - 1;
    let row = this.rows[at];
    if (row.section) return undefined;
    const { top, bottom, height, left } = boxes[at];
    const isIn = (inner, outer) => inner !== undefined && (inner.holder === outer || isIn(inner.holder, outer));
    let place;
    if (!row.step) place = { row, isAfter: false, line: bottom };
    else if (clientY < top + height / 2) place = { row, isAfter: false, line: top };
    else {
      const next = this.rows[at + 1];
      // Right below a step that is open is the first place in it.
      if (isIn(next, row)) place = { row: next, isAfter: false, line: bottom };
      else {
        // After the last step in others, how far to the left it is says which of them it goes after.
        while (row.holder && !isIn(next, row.holder) && clientX < left + 8 + row.depth * DEEPER) row = row.holder;
        place = { row, isAfter: true, line: bottom };
      }
    }
    const { keys, index } = this.drag.row;
    const inside = [...keys, index];
    // Not into itself.
    return inside.every((key, i) => place.row.keys[i] === key) ? undefined : place;
  }

  showPlace(place) {
    const line = $("drop-line");
    line.hidden = !place;
    if (!place) return;
    const plane = $("graph-plane").getBoundingClientRect();
    line.style.top = `${place.line - plane.top - 1}px`;
    line.style.left = `${place.row.depth * DEEPER + 12}px`;
  }

  /** Ends a drag, and leaves the step where it was. */
  drop() {
    if (!this.drag) return;
    this.drag.item.classList.remove("dragged");
    this.drag = undefined;
    $("tree").classList.remove("dragging");
    $("drop-line").hidden = true;
  }
}
