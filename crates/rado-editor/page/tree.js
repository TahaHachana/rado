// The list of steps. Rows are kept and changed in place, so that a click on one still counts when an edit is applied
// at the same moment.

import { icon } from "./icons.js";
import { make } from "./make.js";
import { isFlow, say } from "./model.js";

const plain = (value) => (typeof value === "string" ? value : JSON.stringify(value));
const selector = (value) => [value].flat().map(plain).join(" or ");

/** A condition as people say it. */
export function said(condition) {
  if (typeof condition !== "object" || condition === null) return plain(condition) ?? "";
  const [[name, value] = []] = Object.entries(condition);
  const all = (word) => value.map((one) => (one?.all || one?.any ? `(${said(one)})` : said(one))).join(` ${word} `);
  switch (name) {
    case "exists": return `${selector(value)} exists`;
    case "missing": return `${selector(value)} is missing`;
    case "equals": return Array.isArray(value) ? value.map(plain).join(" = ") : plain(value);
    case "at_most": return value.map(plain).join(" is at most ");
    case "at_least": return value.map(plain).join(" is at least ");
    case "matches": return Array.isArray(value) ? value.map(plain).join(" matches ") : plain(value);
    case "all": return Array.isArray(value) ? all("and") : plain(value);
    case "any": return Array.isArray(value) ? all("or") : plain(value);
    case "not": return `not: ${said(value)}`;
    case "js": return plain(value);
    default: return JSON.stringify(condition);
  }
}

/** Fields that a stage names, some with another name or an order: a list, or an object. */
const names = (fields) => (Array.isArray(fields) ? fields : Object.entries(fields ?? {}))
  .map((field) => (typeof field === "string" ? field : (Array.isArray(field) ? field : Object.entries(field)[0]).join(" "))).join(", ");

/** What a stage of a flow does, in a few words. */
function ofStage({ do: type, bot, file, fields, when, by, field, max }) {
  switch (type) {
    case "bot": return plain(bot);
    case "read": return plain(file);
    case "set": return Object.keys(fields ?? {}).join(", ");
    case "filter": return said(when);
    case "split": return plain(field);
    case "limit": return plain(max);
    default: return names(by);
  }
}

/** What a step does, in a few words. */
function summary(step) {
  if (isFlow()) return ofStage(step);
  const { at, url, next, when, message, key, fields, vars, ms, action, full, read, set, remove, clear } = step;
  const where = at ?? next;
  if (url !== undefined) return plain(url);
  if (where !== undefined) return selector(where);
  const of = message ?? key;
  if (of !== undefined) return plain(of);
  if ((when ?? step.for) !== undefined) return said(when ?? step.for);
  if (ms !== undefined) return `${ms} ms`;
  if (action !== undefined) return plain(action);
  if (full) return "the whole page";
  if (step.do === "cookies") {
    if (clear) return "clear all";
    if (read !== undefined) return `read ${plain(read)}`;
    if (remove !== undefined) return `remove ${plain(remove)}`;
    return `set ${Object.keys(set ?? {}).join(", ")}`;
  }
  return Object.keys({ ...fields, ...vars }).join(", ");
}

/** The arrows in the graph, where steps follow each other to the right, as those of the list. */
const across = { ArrowRight: "ArrowDown", ArrowLeft: "ArrowUp", ArrowDown: "ArrowRight", ArrowUp: "ArrowLeft" };

const times = (count, one, many = `${one}s`) => `${count} ${count === 1 ? one : many}`;

/** What a step did in a run, as a sign and in words. */
function signs(did = {}, warning, here) {
  return did.state ? signsOfStage(did, warning) : signsOfStep(did, warning, here);
}

/** The rows that a stage of a flow had, and what it does (EDT-22). */
function signsOfStage({ state, came, went, absorbed, error }, warning) {
  const sign = [
    { works: "▶\ufe0e", waits: "…", done: "✓", failed: "✗" }[state],
    came === null ? went : `${came} → ${went}`,
    absorbed ? `! ${absorbed}` : "",
    warning && "⚠\ufe0e",
  ].filter((part) => part || part === 0).join(" ");
  const words = [
    { works: "works", waits: "waits for rows", done: "done", failed: "failed", ended: "ended early" }[state],
    came !== null && `${times(came, "row")} came in`,
    `${times(went, "row")} went out`,
    absorbed && `${times(absorbed, "row")} dropped after errors`,
    error,
    warning && `warning: ${warning}`,
  ].filter(Boolean).join(", ");
  return [sign, words];
}

function signsOfStep({ ran = 0, rounds = 0, failed = 0, absorbed = 0, error }, warning, here) {
  // Without the last character, some computers draw a picture.
  const sign = [
    here && (here.isPaused ? "Ⅱ" : "▶\ufe0e"),
    failed ? "✗" : ran && !rounds ? "✓" : "",
    rounds ? `↻ ${rounds}` : ran > 1 && !failed ? ran : "",
    absorbed ? `! ${absorbed}` : "",
    warning && "⚠\ufe0e",
  ].filter(Boolean).join(" ");
  const words = [
    here && (here.isPaused ? "The run is paused here" : "The run is here"),
    ran && `ran ${times(ran, "time")}`,
    rounds && `went round ${times(rounds, "time")}`,
    absorbed && `${times(absorbed, "error")} passed over`,
    failed && "failed",
    error,
    warning && `warning: ${warning}`,
  ].filter(Boolean).join(", ");
  return [sign, words];
}

export class Tree {
  /** `keys` are functions by key combination; `select` is called with the key of a row, and `menu` with a place for it.
   * `extend` selects the rows from the last one that was selected to another too, and `add` one more, or one less. */
  constructor(element, { keys, select, extend, add, toggle, menu, graph, drag }) {
    this.element = element;
    this.rows = [];
    this.closed = new Set();
    this.breaks = new Set();
    this.run = { steps: {} };
    this.warnings = new Map();
    this.select = select;
    this.graph = graph;
    this.drag = drag;
    this.chosen = new Set();
    element.addEventListener("click", (event) => {
      const { target } = event;
      const at = this.items().indexOf(target.closest("[role=treeitem]"));
      if (at < 0) return;
      if (target.closest(".fold")) this.fold(this.shown[at]);
      else if (target.closest(".break") && this.shown[at].step) toggle(this.shown[at].step.id);
      else if (target.closest(".menu")) {
        const { left, bottom } = target.getBoundingClientRect();
        openMenu(this.shown[at].key, left, bottom + 4);
      }
      else if (event.shiftKey) extend(this.shown[at].key);
      else if (event.ctrlKey || event.metaKey) add(this.shown[at].key);
      else select(this.shown[at].key);
    });
    // It is for all selected steps if it was opened on one of them.
    const openMenu = (key, x, y) => {
      if (!this.chosen.has(key)) select(key);
      menu(x, y);
    };
    // Also what the menu key and Shift+F10 do.
    element.addEventListener("contextmenu", (event) => {
      const item = event.target.closest("[role=treeitem]");
      const at = this.items().indexOf(item);
      if (at < 0) return;
      event.preventDefault();
      const { left, bottom } = item.getBoundingClientRect();
      if (event.button === 2) openMenu(this.shown[at].key, event.clientX, event.clientY);
      else openMenu(this.shown[at].key, left, bottom + 4);
    });
    element.addEventListener("keydown", (event) => {
      const at = this.shown.findIndex((row) => row.key === this.selected);
      const row = this.shown[at];
      const isExtended = event.shiftKey && !event.altKey && !event.ctrlKey && !event.metaKey;
      const go = (to) => to && (isExtended ? extend(to.key) : select(to.key));
      const moves = {
        ArrowDown: () => go(this.shown[at + 1]),
        ArrowUp: () => go(this.shown[at - 1]),
        Home: () => go(this.shown[0]),
        End: () => go(this.shown.at(-1)),
        // Not while they select more, or they would fold.
        ...(!isExtended && { ArrowRight: () => (this.closed.has(row.key) ? this.fold(row) : row.holds && go(this.shown[at + 1])),
          ArrowLeft: () => (row.holds && !this.closed.has(row.key) ? this.fold(row) : go(row.holder)) }),
        ...keys,
      };
      const isPlain = !event.altKey && !event.ctrlKey && !event.metaKey;
      // Up folds, and down opens, as for steps.
      const folds = row?.holds && (event.key === "ArrowUp" ? !this.closed.has(row.key) : event.key === "ArrowDown" && this.closed.has(row.key));
      if (graph.isOn && isFlow() && isPlain && across[event.key] && !folds) {
        event.preventDefault();
        return go(graph.next(row, event.key));
      }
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

  /** Shows the steps with breakpoints. */
  mark(marks) {
    Object.assign(this, marks);
    if (this.rows.length) this.show(this.rows, this.selected, this.wrong);
  }

  isHidden(row) {
    return row.holder !== undefined && (this.closed.has(row.holder.key) || this.isHidden(row.holder));
  }

  /**
   * Shows what a run did: `steps` by their id, `current` where it is, and `isPaused`. This is asked for many times in
   * a second, so only what changed is touched, and nothing is laid out again.
   */
  follow(run) {
    this.run = run;
    // Inside a folded step, it is shown there.
    let current = run.current && this.rows.find((row) => row.step?.id === run.current);
    while (current && this.isHidden(current)) current = current.holder;
    this.shown?.forEach((row, i) => {
      const item = this.element.children[i];
      const did = Object.hasOwn(run.steps, row.step?.id) ? run.steps[row.step.id] : undefined;
      const warning = this.warnings.get(row.key);
      const isCurrent = current !== undefined && row === current;
      const [sign, words] = signs(did, warning, isCurrent && run);
      const badge = item.lastElementChild;
      if (badge.textContent !== sign) badge.textContent = sign;
      if (badge.title !== words) {
        badge.title = words;
        if (words) badge.setAttribute("aria-label", words);
        else badge.removeAttribute("aria-label");
      }
      if (isCurrent !== item.hasAttribute("aria-current")) {
        if (isCurrent) item.setAttribute("aria-current", "step");
        else item.removeAttribute("aria-current");
      }
      for (const name of ["ran", "failed", "absorbed"]) item.classList.toggle(name, Boolean(did?.[name]));
      item.classList.toggle("warned", warning !== undefined);
    });
    this.graph.count(run.steps);
  }

  /** `wrong` are the keys of rows with problems, `warnings` texts by the key of a row, and `chosen` the keys of all selected rows. */
  show(rows, selected, wrong, warnings = this.warnings, chosen = this.chosen) {
    Object.assign(this, { rows, selected, wrong, warnings, chosen });
    // A selected step is never hidden.
    let holder = rows.find((row) => row.key === selected)?.holder;
    for (; holder; holder = holder.holder) this.closed.delete(holder.key);
    this.shown = rows.filter((row) => !this.isHidden(row));
    while (this.element.children.length > this.shown.length) this.element.lastChild.remove();
    while (this.element.children.length < this.shown.length) {
      this.element.append(make(
        "div",
        { role: "treeitem" },
        make("span", { class: "break", title: "Pause before this step (b)" }),
        make("span", { class: "fold", "aria-hidden": "true" }),
        make("span", { class: "word" }),
        make("span", { class: "icon" }),
        make("code"),
        " ",
        make("span", { class: "id" }),
        " ",
        make("span", { class: "summary" }),
        make("span", { class: "menu", "aria-hidden": "true", title: "What can be done to it (right click)" }),
        make("span", { class: "did", role: "img" }),
      ));
    }
    this.shown.forEach((row, i) => {
      const item = this.element.children[i];
      const [stop, fold, word, drawn, type, id, about] = item.children;
      const set = (element, text) => element.textContent !== text && (element.textContent = text);
      const isOpen = !this.closed.has(row.key);
      const breaks = this.breaks.has(row.step?.id);
      set(stop, breaks ? "●" : "");
      if (breaks) stop.setAttribute("aria-label", "Breakpoint");
      else stop.removeAttribute("aria-label");
      set(fold, row.holds ? (isOpen ? "▾" : "▸") : "");
      set(word, row.word);
      set(type, row.step?.do ?? "");
      if (item.dataset.type !== (row.step?.do ?? "")) {
        item.dataset.type = row.step?.do ?? "";
        drawn.replaceWith(row.step ? icon(row.step.do) : make("span", { class: "icon" }));
      }
      set(id, row.step?.id ?? say("No steps"));
      set(about, row.step ? summary(row.step) : "");
      item.className = [!row.step && "none", wrong.has(row.key) && "wrong"].filter(Boolean).join(" ");
      item.style.setProperty("--depth", row.depth);
      item.setAttribute("aria-level", row.depth + 1);
      if (row.holds) item.setAttribute("aria-expanded", isOpen);
      else item.removeAttribute("aria-expanded");
      item.setAttribute("aria-invalid", wrong.has(row.key));
      item.setAttribute("aria-selected", chosen.has(row.key));
      item.tabIndex = row.key === selected ? 0 : -1;
    });
    this.follow(this.run);
    this.drag.show(this.shown);
    this.graph.place(this.shown, this.element.children, selected);
  }

  focus() {
    const item = this.element.querySelector("[tabindex='0']");
    item?.focus();
    item?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
}
