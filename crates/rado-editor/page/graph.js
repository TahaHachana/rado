// Where the steps are in the graph (EDT-13). It places the rows of the list, and draws what is between them. The bot's
// file knows nothing of it.

const $ = (id) => document.getElementById(id);

/** The size of a step, and of what is less than one: a section, or the place of the first step. */
const [WIDTH, HEIGHT, LOW] = [200, 46, 28];
/** Between steps, between branches, around steps in a box, and for the word above a branch. */
const [GAP, APART, INSIDE, WORD] = [24, 24, 12, 18];
/** Around all of it. */
const AROUND = 16;
const [LEAST, MOST] = [0.2, 2];

const heightOf = (row) => (row.step ? HEIGHT : LOW);

/** The lists of steps in `rows`, by the key of what holds them: rows that are next to each other. */
function listsIn(rows) {
  const held = new Map();
  for (const row of rows) {
    if (row.section) continue;
    if (!held.has(row.holder?.key)) held.set(row.holder?.key, new Map());
    const lists = held.get(row.holder?.key);
    const name = row.keys.join("\n");
    if (!lists.has(name)) lists.set(name, []);
    lists.get(name).push(row);
  }
  return (row) => [...(held.get(row?.key)?.values() ?? [])];
}

/**
 * Where everything goes: `places` by the key of the row, `boxes` around steps, `lines`, the words above branches with how
 * far they are up, and the size of it all.
 */
export function lay(rows) {
  const [places, boxes, lines, words] = [new Map(), [], [], new Map()];
  const listsOf = listsIn(rows);

  // Each part says how far it reaches to both sides of its middle, and how high it is. `put` then puts it somewhere.
  const layStep = (row) => {
    const height = heightOf(row);
    const node = { left: WIDTH / 2, right: WIDTH / 2, height, put: (x, y) => places.set(row.key, { x: x - WIDTH / 2, y, width: WIDTH, height }) };
    const lists = listsOf(row);
    if (!row.step || !lists.length) return node;
    const inner = lists.map(layList);
    if (lists.length === 1 && !lists[0][0].word) {
      const [steps] = inner;
      const [left, right] = [Math.max(steps.left, node.left) + INSIDE, Math.max(steps.right, node.right) + INSIDE];
      const all = INSIDE + height + GAP + steps.height + INSIDE;
      return { left, right, height: all, isBox: true, put(x, y) {
        boxes.push({ key: row.key, x: x - left, y, width: left + right, height: all });
        node.put(x, y + INSIDE);
        lines.push(`M${x} ${y + INSIDE + height}v${GAP}`);
        steps.put(x, y + INSIDE + height + GAP);
      } };
    }
    const wide = inner.reduce((sum, { left, right }) => sum + left + right, APART * (inner.length - 1));
    const high = Math.max(...inner.map((branch) => branch.height));
    const top = height + GAP + WORD;
    const side = Math.max(wide / 2, node.left);
    return { left: side, right: side, height: top + high + GAP, put(x, y) {
      node.put(x, y);
      let from = x - wide / 2;
      inner.forEach((branch, i) => {
        const at = from + branch.left;
        lines.push(`M${x} ${y + height}V${y + height + GAP / 2}H${at}V${y + top}`);
        branch.put(at, y + top);
        lines.push(`M${at} ${y + top + branch.height}V${y + top + high + GAP / 2}H${x}V${y + top + high + GAP}`);
        const [first] = lists[i];
        // Above the box, if there is one.
        words.set(first.key, { word: first.word || "then", up: WORD + (branch.startsWithBox ? INSIDE : 0) });
        from += branch.left + branch.right + APART;
      });
    } };
  };

  const layList = (list) => {
    const steps = list.map(layStep);
    const most = (side) => Math.max(...steps.map((step) => step[side]));
    const height = steps.reduce((sum, step) => sum + step.height, GAP * (steps.length - 1));
    return { left: most("left"), right: most("right"), height, startsWithBox: steps[0].isBox, put(x, y) {
      steps.forEach((step, i) => {
        if (i) lines.push(`M${x} ${y}v${GAP}`);
        if (i) y += GAP;
        step.put(x, y);
        y += step.height;
      });
    } };
  };

  const sections = rows.filter((row) => row.section);
  const wide = WIDTH / 2;
  const head = sections.length * wide + Math.max(0, sections.length - 1) * INSIDE;
  const [all] = listsOf(undefined).map(layList);
  const middle = AROUND + Math.max(all?.left ?? 0, head / 2);
  sections.forEach((row, i) => places.set(row.key, { x: middle - head / 2 + i * (wide + INSIDE), y: AROUND, width: wide, height: LOW }));
  const top = AROUND + (sections.length ? LOW + GAP : 0);
  all?.put(middle, top);
  return { places, boxes, lines, words, width: middle + Math.max(all?.right ?? 0, head / 2) + AROUND, height: top + (all?.height ?? 0) + AROUND };
}

export class Graph {
  constructor() {
    this.isOn = false;
    this.zoom = 1;
    const view = $("graph");
    view.addEventListener("wheel", (event) => {
      // Also what two fingers on a touchpad do.
      if (!this.isOn || !event.ctrlKey) return;
      event.preventDefault();
      this.zoomTo(this.zoom * Math.exp(-event.deltaY / 300), event);
    }, { passive: false });
    let from;
    view.addEventListener("pointerdown", (event) => {
      if (!this.isOn || event.button !== 0 || event.target.closest("[role=treeitem]")) return;
      // Its scrollbars are its own.
      const box = view.getBoundingClientRect();
      if (event.clientX - box.left >= view.clientWidth || event.clientY - box.top >= view.clientHeight) return;
      from = { x: event.clientX + view.scrollLeft, y: event.clientY + view.scrollTop };
      view.setPointerCapture(event.pointerId);
    });
    view.addEventListener("pointermove", (event) => from && view.scrollTo(from.x - event.clientX, from.y - event.clientY));
    for (const name of ["pointerup", "pointercancel"]) view.addEventListener(name, () => (from = undefined));
    $("zoom").addEventListener("click", ({ target }) => {
      const by = target.closest("button")?.dataset.zoom;
      if (by === "fit") this.fit();
      else if (by) this.zoomTo(this.zoom * Number(by));
    });
  }

  /** Changes how large it is, and keeps what is under the mouse there, or else what is in the middle. */
  zoomTo(zoom, event) {
    const view = $("graph");
    const box = view.getBoundingClientRect();
    const [x, y] = event ? [event.clientX - box.left, event.clientY - box.top] : [view.clientWidth / 2, view.clientHeight / 2];
    const before = this.zoom;
    this.zoom = Math.min(MOST, Math.max(LEAST, zoom));
    const by = this.zoom / before;
    const [left, top] = [(view.scrollLeft + x) * by - x, (view.scrollTop + y) * by - y];
    $("graph-plane").style.zoom = this.zoom;
    view.scrollTo(left, top);
  }

  /** Shows all of it, but never larger than it is. */
  fit() {
    const [view, { width, height }] = [$("graph"), this.size];
    this.zoomTo(Math.min(1, view.clientWidth / width, view.clientHeight / height));
  }

  /** Turns it on or off. The rows must be shown again then. */
  turn(isOn) {
    this.isOn = isOn;
    $("steps").classList.toggle("graph", isOn);
    $("graph-plane").removeAttribute("style");
    if (isOn) $("graph-plane").style.zoom = this.zoom;
    else for (const item of $("tree").children) item.removeAttribute("style");
    this.shown = undefined;
  }

  /** Puts the element of each row in its place. */
  place(rows, items, selected) {
    if (!this.isOn) return;
    const { places, boxes, lines, words, width, height } = lay(rows);
    this.size = { width, height };
    rows.forEach((row, i) => {
      const { style, children } = items[i];
      const at = places.get(row.key);
      for (const [name, value] of [["left", at.x], ["top", at.y], ["width", at.width], ["height", at.height]]) {
        const length = `${value}px`;
        if (style[name] !== length) style[name] = length;
      }
      const { word, up } = words.get(row.key) ?? {};
      if (!word) return;
      children[2].textContent = word;
      children[2].style.top = `${-up}px`;
    });
    Object.assign($("graph-plane").style, { width: `${width}px`, height: `${height}px` });
    const drawn = $("graph-lines");
    // The lines are over the boxes.
    drawn.lastElementChild.setAttribute("d", lines.join(""));
    while (drawn.children.length - 1 > boxes.length) drawn.firstElementChild.remove();
    while (drawn.children.length - 1 < boxes.length) drawn.prepend(document.createElementNS(drawn.namespaceURI, "rect"));
    boxes.forEach(({ key, ...box }, i) => {
      const rect = drawn.children[i];
      for (const name in box) rect.setAttribute(name, box[name]);
      rect.dataset.of = key;
    });
    if (this.shown === selected) return;
    const isFirst = this.shown === undefined;
    this.shown = selected;
    items[rows.findIndex((row) => row.key === selected)]?.scrollIntoView({ block: "nearest", inline: isFirst ? "center" : "nearest" });
  }
}
