// Where the steps are in the graph (EDT-13). It places the rows of the list, and draws what is between them. The bot's
// file knows nothing of it.

import { make } from "./make.js";
import { isFlow, isInside, say } from "./model.js";

const $ = (id) => document.getElementById(id);

/** The size of a step, and of the place of the first one. */
const [WIDTH, HEIGHT, LOW] = [212, 46, 28];
/** Between steps, between branches, around steps in a box, and for the word above a branch. */
const [GAP, APART, INSIDE, WORD] = [28, 12, 12, 18];
/** Between the stages of a flow, where a line also says how many rows went through it, and from where lines meet to the stage. */
const [LONG, MEET] = [64, 10];
/** Around all of it. */
const AROUND = 16;
/** What is after the last step in a box, and from there to the place for another step. */
const [END, NEAR] = [24, 12];
/** How near a step must be dragged to a place, and how far to be dragged at all. */
const [REACH, FAR] = [130, 5];
const [LEAST, MOST] = [0.2, 2];

const heightOf = (row) => (row.step ? HEIGHT : LOW);

/** The lists of steps in `rows`, by the key of what holds them: rows that are next to each other. */
function listsIn(rows) {
  const held = new Map();
  for (const row of rows) {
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
 * far they are up and to the left, `slots` where a step can go, `counts` for the rows after a stage, and the size of it all.
 */
export function lay(rows) {
  const [places, boxes, lines, words, slots, counts] = [new Map(), [], [], new Map(), [], []];
  const gap = isFlow() ? LONG : GAP;
  const listsOf = listsIn(rows);

  // Each part says how far it reaches above and below its middle, and how wide it is. `put` then puts its left end somewhere.
  /** A stage where the lines of its sources come together. If rows come in too, these have the line above the others. */
  const layMeeting = (row, lists, comesIn) => {
    const inner = lists.map(layList);
    const half = HEIGHT / 2;
    const high = inner.reduce((sum, { up, down }) => sum + WORD + up + down, APART * (inner.length - 1));
    const long = Math.max(...inner.map((source) => source.width));
    const [up, down] = comesIn ? [half, half + APART + high] : [Math.max(high / 2, half), Math.max(high / 2, half)];
    return { up, down, width: long + gap + WIDTH, put(x, y) {
      const at = x + long + gap;
      places.set(row.key, { x: at, y: y - half, width: WIDTH, height: HEIGHT });
      if (comesIn) lines.push(`M${x} ${y}H${at}`);
      let from = comesIn ? y + half + APART : y - high / 2;
      inner.forEach((source, i) => {
        const line = from + WORD + source.up;
        source.put(x, line);
        lines.push(`M${x + source.width} ${line}H${at - MEET}V${y}H${at}`);
        // At the start of the line, which is not where its first stage is if that is one like this.
        const [first] = lists[i];
        const place = places.get(first.key);
        words.set(first.key, { word: first.word || "with", up: place.y - from, left: place.x - x });
        from += WORD + source.up + source.down + APART;
      });
    } };
  };

  const layStep = (row, i) => {
    const height = heightOf(row);
    const half = height / 2;
    const node = { up: half, down: half, width: WIDTH, put: (x, y) => places.set(row.key, { x, y: y - half, width: WIDTH, height }) };
    const lists = listsOf(row);
    if (!row.step || !lists.length) return node;
    if (isFlow()) return layMeeting(row, lists, i > 0 || row.step.do !== "merge");
    const inner = lists.map(layList);
    if (lists.length === 1 && !lists[0][0].word) {
      const [steps] = inner;
      const [up, down] = [Math.max(steps.up, half) + INSIDE, Math.max(steps.down, half) + INSIDE];
      const width = INSIDE + WIDTH + GAP + steps.width + END;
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
    const width = steps.reduce((sum, step) => sum + step.width, gap * (steps.length - 1));
    // How far the box of the first step reaches above that step.
    const above = steps[0].isBox ? steps[0].up - heightOf(list[0]) / 2 : 0;
    return { up: most("up"), down: most("down"), width, above, put(x, y) {
      steps.forEach((step, i) => {
        // Nothing can come before a `merge`, whose sources are there.
        if (i || !isFlow() || list[0].step?.do !== "merge") slots.push({ x: x + (i ? gap / 2 : -NEAR), y, row: list[i], isAfter: false });
        if (i) lines.push(`M${x} ${y}h${gap}`);
        if (i) x += gap;
        step.put(x, y);
        x += step.width;
        if (isFlow() && list[i].step) counts.push({ x, y, id: list[i].step.id });
      });
      if (list[0].step) slots.push({ x: x + (isFlow() ? gap / 2 : NEAR), y, row: list.at(-1), isAfter: true });
    } };
  };

  const [all] = listsOf(undefined).map(layList);
  // The place before the first step is left of it.
  const start = AROUND + NEAR;
  all.put(start, AROUND + all.up);
  // The rows that come out of a flow.
  const isGiven = isFlow() && rows[0].step;
  if (isGiven) lines.push(`M${start + all.width} ${AROUND + all.up}h${gap}`);
  return { places, boxes, lines, words, slots, counts, width: start + all.width + (isGiven ? gap : END) + AROUND, height: all.up + all.down + 2 * AROUND };
}

export class Graph {
  /** `add` is asked for a step in a place, `moved` says which rows go with one, and `move` moves those to a place.
   * `select` selects the stage whose rows a line has. */
  constructor({ add, moved, move, select }) {
    this.isOn = false;
    this.did = {};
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
      if (!this.isOn || event.button !== 0 || event.target.closest("[role=treeitem], button")) return;
      // Its scrollbars are its own.
      const box = view.getBoundingClientRect();
      if (event.clientX - box.left >= view.clientWidth || event.clientY - box.top >= view.clientHeight) return;
      from = { x: event.clientX + view.scrollLeft, y: event.clientY + view.scrollTop };
      view.setPointerCapture(event.pointerId);
    });
    view.addEventListener("pointermove", (event) => from && view.scrollTo(from.x - event.clientX, from.y - event.clientY));
    for (const name of ["pointerup", "pointercancel"]) view.addEventListener(name, () => (from = undefined));
    this.listenToDrags(moved, move);
    $("graph-slots").addEventListener("mousedown", (event) => event.preventDefault());
    $("graph-slots").addEventListener("click", ({ target }) => {
      const slot = this.slots[[...$("graph-slots").children].indexOf(target)];
      if (slot) add(slot.row, slot.isAfter);
    });
    $("graph-counts").addEventListener("mousedown", (event) => event.preventDefault());
    $("graph-counts").addEventListener("click", ({ target }) => target.dataset.of && select(target.dataset.of));
    $("zoom").addEventListener("click", ({ target }) => {
      const by = target.closest("button")?.dataset.zoom;
      if (by === "fit") this.fit();
      else if (by) this.zoomTo(this.zoom * Number(by));
    });
  }

  /** Moves steps that are dragged. */
  listenToDrags(moved, move) {
    const view = $("graph");
    /** Where the mouse is in the graph, whatever is scrolled and zoomed. */
    const at = ({ clientX, clientY }) => {
      const box = $("graph-plane").getBoundingClientRect();
      return { x: (clientX - box.left) / this.zoom, y: (clientY - box.top) / this.zoom };
    };
    view.addEventListener("pointerdown", (event) => {
      const item = event.target.closest("[role=treeitem]");
      const row = this.rows?.[[...$("tree").children].indexOf(item)];
      if (!this.isOn || event.button !== 0 || !row?.step || event.target.closest(".fold, .break, .menu")) return;
      this.drag = { row, items: [], from: at(event), pointer: event.pointerId };
    });
    view.addEventListener("pointermove", (event) => {
      const { drag } = this;
      if (!drag) return;
      // It was let go elsewhere.
      if (!event.buttons) return this.drop();
      const { x, y } = at(event);
      const [right, down] = [x - drag.from.x, y - drag.from.y];
      if (!drag.isMoving) {
        if (Math.hypot(right, down) * this.zoom < FAR) return;
        // Not before, or it would be no click any more.
        view.setPointerCapture(drag.pointer);
        drag.isMoving = true;
        view.classList.add("dragging");
        drag.rows = moved(drag.row);
        drag.items = [...$("tree").children].filter((_, i) => drag.rows.some(({ key }) => key === this.rows[i].key));
        for (const item of drag.items) item.classList.add("dragged");
      }
      for (const item of drag.items) item.style.transform = `translate(${right}px, ${down}px)`;
      let near = REACH;
      let nearest = -1;
      this.slots.forEach((slot, i) => {
        const far = Math.hypot(slot.x - x, slot.y - y);
        if (far >= near || isInside(slot.row, drag.rows)) return;
        [near, nearest] = [far, i];
      });
      drag.slot = this.slots[nearest];
      [...$("graph-slots").children].forEach((button, i) => button.classList.toggle("nearest", i === nearest));
      // What is further on comes when the mouse is near the edge.
      const box = view.getBoundingClientRect();
      const by = (place, low, high) => (place < low + 30 ? -12 : place > high - 30 ? 12 : 0);
      view.scrollBy(by(event.clientX, box.left, box.right), by(event.clientY, box.top, box.bottom));
    });
    view.addEventListener("pointerup", () => {
      const { row, slot, isMoving } = this.drag ?? {};
      this.drop();
      if (isMoving && slot) move(row, slot.row, slot.isAfter);
    });
    view.addEventListener("pointercancel", () => this.drop());
    document.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" || !this.drag?.isMoving) return;
      event.stopPropagation();
      this.drop();
    }, true);
  }

  /** Ends a drag, and leaves the step where it was. */
  drop() {
    if (!this.drag) return;
    const { items } = this.drag;
    this.drag = undefined;
    for (const item of items) {
      item.classList.remove("dragged");
      item.style.transform = "";
    }
    $("graph").classList.remove("dragging");
    $("graph-slots").querySelector(".nearest")?.classList.remove("nearest");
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
      const [name, keys] = document.querySelector(`#step-menu [data-act=${act}]`).children;
      name.textContent = say(does);
      keys.textContent = `Alt+${arrow}`;
    }
    this.shown = undefined;
  }

  /** The row that an arrow leads to from another in a flow, along the lines and from one to the next. */
  next(row, arrow) {
    const lists = [...Map.groupBy(this.rows, (other) => other.keys.join("\n")).values()];
    const own = lists.find((list) => list.includes(row));
    const at = own.indexOf(row);
    const sources = lists.filter(([first]) => first.holder === row);
    if (arrow === "ArrowRight") return own[at + 1] ?? row.holder;
    if (arrow === "ArrowLeft") return own[at - 1] ?? (row.step?.do === "merge" ? sources[0]?.at(-1) : undefined);
    if (sources.length) return sources[0].at(-1);
    if (!row.holder) return undefined;
    // The stage of the source above or below that is nearest.
    const beside = lists.filter(([first]) => first.holder === row.holder);
    const to = beside[beside.indexOf(own) + (arrow === "ArrowDown" ? 1 : -1)];
    const far = ({ key }) => Math.abs(this.places.get(key).x - this.places.get(row.key).x);
    if (to) return to.reduce((best, other) => (far(other) < far(best) ? other : best));
    return arrow === "ArrowUp" ? row.holder : undefined;
  }

  /** Says at each line how many rows went through it. `did` is what each stage did, by its id. */
  count(did) {
    this.did = did;
    if (!this.isOn) return;
    for (const label of $("graph-counts").children) {
      const { state, went } = (Object.hasOwn(did, label.dataset.of) && did[label.dataset.of]) || {};
      const text = state ? went.toLocaleString("en", went < 100000 ? {} : { notation: "compact", maximumFractionDigits: 1 }) : "";
      if (label.textContent === text) continue;
      label.textContent = text;
      label.title = text && `${went.toLocaleString("en")} row${went === 1 ? "" : "s"} after ${label.dataset.of}`;
    }
  }

  /** Puts the element of each row in its place. */
  place(rows, items, selected) {
    if (!this.isOn) return;
    // What is dragged may be gone.
    this.drop();
    const { places, boxes, lines, words, slots, counts, width, height } = lay(rows);
    Object.assign(this, { rows, slots, places });
    this.size = { width, height };
    rows.forEach((row, i) => {
      const { style, children } = items[i];
      const at = places.get(row.key);
      for (const [name, value] of [["left", at.x], ["top", at.y], ["width", at.width], ["height", at.height]]) {
        const length = `${value}px`;
        if (style[name] !== length) style[name] = length;
      }
      const { word, up, left = 0 } = words.get(row.key) ?? {};
      if (!word) return;
      children[2].textContent = word;
      children[2].style.top = `${-up}px`;
      children[2].style.left = left ? `${4 - left}px` : "";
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
    const holder = $("graph-slots");
    while (holder.children.length > slots.length) holder.lastChild.remove();
    while (holder.children.length < slots.length) holder.append(make("button", { type: "button", tabindex: -1, title: "Add a step here" }, "+"));
    slots.forEach(({ x, y }, i) => {
      const { style } = holder.children[i];
      const [left, top] = [`${x}px`, `${y}px`];
      if (style.left !== left) style.left = left;
      if (style.top !== top) style.top = top;
    });
    $("graph-counts").replaceChildren(...counts.map(({ x, y, id }) => {
      const label = make("button", { type: "button", tabindex: -1, "data-of": id });
      Object.assign(label.style, { left: `${x}px`, top: `${y}px`, width: `${LONG}px` });
      return label;
    }));
    this.count(this.did);
    if (this.shown === selected) return;
    this.shown = selected;
    items[rows.findIndex((row) => row.key === selected)]?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
}
