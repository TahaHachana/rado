// Where the steps are in the graph (EDT-13). It places the rows of the list, and draws what is between them. The bot's
// file knows nothing of it.

const $ = (id) => document.getElementById(id);

/** The size of a step, and of what is less than one: a section, or the place of the first step. */
const [WIDTH, HEIGHT, LOW] = [200, 46, 28];
/** Between steps, between branches, around steps in a box, and for the word above a branch. */
const [GAP, APART, INSIDE, WORD] = [28, 12, 12, 18];
/** Around all of it. */
const AROUND = 16;
/** How wide a section is, and between two of them. */
const [NARROW, BETWEEN] = [90, 8];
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

  // Each part says how far it reaches above and below its middle, and how wide it is. `put` then puts its left end somewhere.
  const layStep = (row) => {
    const height = heightOf(row);
    const half = height / 2;
    const node = { up: half, down: half, width: WIDTH, put: (x, y) => places.set(row.key, { x, y: y - half, width: WIDTH, height }) };
    const lists = listsOf(row);
    if (!row.step || !lists.length) return node;
    const inner = lists.map(layList);
    if (lists.length === 1 && !lists[0][0].word) {
      const [steps] = inner;
      const [up, down] = [Math.max(steps.up, half) + INSIDE, Math.max(steps.down, half) + INSIDE];
      const width = INSIDE + WIDTH + GAP + steps.width + INSIDE;
      return { up, down, width, isBox: true, put(x, y) {
        boxes.push({ key: row.key, x, y: y - up, width, height: up + down });
        node.put(x + INSIDE, y);
        lines.push(`M${x + INSIDE + WIDTH} ${y}h${GAP}`);
        steps.put(x + INSIDE + WIDTH + GAP, y);
      } };
    }
    const high = inner.reduce((sum, { up, down }) => sum + WORD + up + down, APART * (inner.length - 1));
    const long = Math.max(...inner.map((branch) => branch.width));
    const side = Math.max(high / 2, half);
    return { up: side, down: side, width: WIDTH + GAP + long + GAP, put(x, y) {
      node.put(x, y);
      const start = x + WIDTH + GAP;
      const end = start + long + GAP;
      let from = y - high / 2;
      inner.forEach((branch, i) => {
        const at = from + WORD + branch.up;
        lines.push(`M${x + WIDTH} ${y}H${start - GAP / 2}V${at}H${start}`);
        branch.put(start, at);
        lines.push(`M${start + branch.width} ${at}H${end - GAP / 2}V${y}H${end}`);
        const [first] = lists[i];
        // Above the box, if there is one.
        words.set(first.key, { word: first.word || "then", up: WORD + branch.above });
        from += WORD + branch.up + branch.down + APART;
      });
    } };
  };

  const layList = (list) => {
    const steps = list.map(layStep);
    const most = (side) => Math.max(...steps.map((step) => step[side]));
    const width = steps.reduce((sum, step) => sum + step.width, GAP * (steps.length - 1));
    // How far the box of the first step reaches above that step.
    const above = steps[0].isBox ? steps[0].up - heightOf(list[0]) / 2 : 0;
    return { up: most("up"), down: most("down"), width, above, put(x, y) {
      steps.forEach((step, i) => {
        if (i) lines.push(`M${x} ${y}h${GAP}`);
        if (i) x += GAP;
        step.put(x, y);
        x += step.width;
      });
    } };
  };

  // The sections are before the first step, one below the other.
  const sections = rows.filter((row) => row.section);
  const pile = sections.length * LOW + Math.max(0, sections.length - 1) * BETWEEN;
  const [all] = listsOf(undefined).map(layList);
  const middle = AROUND + Math.max(all?.up ?? 0, pile / 2);
  sections.forEach((row, i) => places.set(row.key, { x: AROUND, y: middle - pile / 2 + i * (LOW + BETWEEN), width: NARROW, height: LOW }));
  const start = AROUND + (sections.length ? NARROW + GAP : 0);
  all?.put(start, middle);
  return { places, boxes, lines, words, width: start + (all?.width ?? 0) + AROUND, height: middle + Math.max(all?.down ?? 0, pile / 2) + AROUND };
}

export class Graph {
  constructor() {
    this.isOn = false;
    this.zoom = 1;
    const view = $("graph");
    view.addEventListener("wheel", (event) => {
      // Also what two fingers on a touchpad do.
      if (!this.isOn) return;
      if (!event.ctrlKey) {
        // Most mice can only turn it up and down. That scrolls along the steps, unless there is something above or below.
        if (event.shiftKey || event.deltaX || view.scrollHeight > view.clientHeight) return;
        event.preventDefault();
        view.scrollLeft += event.deltaY * (event.deltaMode ? 40 : 1);
        return;
      }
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
    $("tree").ariaOrientation = isOn ? "horizontal" : "vertical";
    // The way that steps are moved is that of the graph.
    const moves = isOn
      ? { up: ["←", "Move back"], down: ["→", "Move on"], in: ["↓", "Move into the step before"], out: ["↑", "Move out"] }
      : { up: ["↑", "Move up"], down: ["↓", "Move down"], in: ["→", "Move into the step before"], out: ["←", "Move out"] };
    for (const [act, [arrow, does]] of Object.entries(moves)) {
      const button = document.querySelector(`#toolbar [data-act=${act}]`);
      Object.assign(button, { textContent: arrow, title: `${does} (Alt+${arrow})`, ariaLabel: does });
    }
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
    this.shown = selected;
    items[rows.findIndex((row) => row.key === selected)]?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
}
