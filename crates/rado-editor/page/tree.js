// The list of steps. Rows are kept and changed in place, so that a click on one still counts when an edit is applied
// at the same moment.

import { make } from "./make.js";

/** What a step does, in a few words. */
function summary(step) {
  const { at, url, next, when, message, key, fields } = step;
  const of = url ?? at ?? next ?? message ?? key ?? when ?? step.for ?? (fields && Object.keys(fields).join(", "));
  if (of === undefined) return "";
  return typeof of === "string" ? of : JSON.stringify(of);
}

/** The arrows in the graph, where steps follow each other to the right, as those of the list. */
const across = { ArrowRight: "ArrowDown", ArrowLeft: "ArrowUp", ArrowDown: "ArrowRight", ArrowUp: "ArrowLeft" };

export class Tree {
  /** `keys` are functions by key combination; `select` is called with the key of a row. */
  constructor(element, { keys, select, toggle, graph }) {
    this.element = element;
    this.rows = [];
    this.closed = new Set();
    this.breaks = new Set();
    this.select = select;
    this.graph = graph;
    element.addEventListener("click", ({ target }) => {
      const at = this.items().indexOf(target.closest("[role=treeitem]"));
      if (at < 0) return;
      if (target.closest(".fold")) this.fold(this.shown[at]);
      else if (target.closest(".break") && this.shown[at].step) toggle(this.shown[at].step.id);
      else select(this.shown[at].key);
    });
    element.addEventListener("keydown", (event) => {
      const at = this.shown.findIndex((row) => row.key === this.selected);
      const row = this.shown[at];
      const go = (to) => to && select(to.key);
      const moves = {
        ArrowDown: () => go(this.shown[at + 1]),
        ArrowUp: () => go(this.shown[at - 1]),
        Home: () => go(this.shown[0]),
        End: () => go(this.shown.at(-1)),
        ArrowRight: () => (this.closed.has(row.key) ? this.fold(row) : row.holds && go(this.shown[at + 1])),
        ArrowLeft: () => (row.holds && !this.closed.has(row.key) ? this.fold(row) : go(row.holder)),
        ...keys,
      };
      const key = (graph.isOn && across[event.key]) || event.key;
      const name = (event.altKey ? "Alt+" : "") + (event.ctrlKey || event.metaKey ? "Ctrl+" : "") + key;
      if (!moves[name]) return;
      event.preventDefault();
      moves[name]();
    });
  }

  items() {
    return [...this.element.children];
  }

  fold(row) {
    if (!this.closed.delete(row.key)) this.closed.add(row.key);
    this.show(this.rows, this.selected, this.wrong);
  }

  /** Shows the steps with breakpoints, or the one where the run is paused. */
  mark(marks) {
    Object.assign(this, marks);
    if (this.rows.length) this.show(this.rows, this.selected, this.wrong);
  }

  /** `wrong` are the keys of rows with problems. */
  show(rows, selected, wrong) {
    Object.assign(this, { rows, selected, wrong });
    // A selected step is never hidden.
    let holder = rows.find((row) => row.key === selected)?.holder;
    for (; holder; holder = holder.holder) this.closed.delete(holder.key);
    const isHidden = (row) => row.holder && (this.closed.has(row.holder.key) || isHidden(row.holder));
    this.shown = rows.filter((row) => !isHidden(row));
    while (this.element.children.length > this.shown.length) this.element.lastChild.remove();
    while (this.element.children.length < this.shown.length) {
      this.element.append(make(
        "div",
        { role: "treeitem" },
        make("span", { class: "break", title: "Pause before this step (b)" }),
        make("span", { class: "fold", "aria-hidden": "true" }),
        make("span", { class: "word" }),
        make("code"),
        " ",
        make("span", { class: "id" }),
        " ",
        make("span", { class: "summary" }),
      ));
    }
    this.shown.forEach((row, i) => {
      const item = this.element.children[i];
      const [stop, fold, word, type, id, about] = item.children;
      const set = (element, text) => element.textContent !== text && (element.textContent = text);
      const isOpen = !this.closed.has(row.key);
      const breaks = this.breaks.has(row.step?.id);
      const isCurrent = row.step !== undefined && row.step.id === this.current;
      set(stop, breaks ? "●" : "");
      if (breaks) stop.setAttribute("aria-label", "Breakpoint");
      else stop.removeAttribute("aria-label");
      if (isCurrent) item.setAttribute("aria-current", "step");
      else item.removeAttribute("aria-current");
      set(fold, row.holds ? (isOpen ? "▾" : "▸") : "");
      set(word, row.word);
      set(type, row.section ? "" : (row.step?.do ?? ""));
      set(id, row.section ?? row.step?.id ?? "No steps");
      set(about, row.step ? summary(row.step) : "");
      item.className = [row.section && "section", !row.step && !row.section && "none", wrong.has(row.key) && "wrong"].filter(Boolean).join(" ");
      item.style.setProperty("--depth", row.depth);
      item.setAttribute("aria-level", row.depth + 1);
      if (row.holds) item.setAttribute("aria-expanded", isOpen);
      else item.removeAttribute("aria-expanded");
      item.setAttribute("aria-invalid", wrong.has(row.key));
      item.setAttribute("aria-selected", row.key === selected);
      item.tabIndex = row.key === selected ? 0 : -1;
    });
    this.graph.place(this.shown, this.element.children, selected);
  }

  focus() {
    const item = this.element.querySelector("[aria-selected=true]");
    item?.focus();
    item?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
}
