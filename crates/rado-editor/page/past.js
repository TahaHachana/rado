// Looking back at runs, step by step (EDT-7).

import { button, make } from "./make.js";

const $ = (id) => document.getElementById(id);

/** When it was on the person's clock, such as `2026-12-27 16:50:00`, which is how Swedish has it. */
const local = (time) => new Date(time).toLocaleString("sv");

const about = ({ ok, interrupted, rows, started, run }, isGoing) => {
  const how = isGoing ? "under way" : ok === undefined ? "did not end" : interrupted ? "ended early" : ok ? "ok" : "failed";
  return `${started ? local(started) : run}  ${how}${rows === undefined ? "" : `, ${rows} row${rows === 1 ? "" : "s"}`}`;
};

export class Past {
  /** `ask` asks rado; `select` selects a step of the bot; `showRows` shows the rows of a run, and `showDid` what its steps did; `going` has the id of the run under way, if one is. */
  constructor({ ask, complain, select, showRows, showDid, going }) {
    Object.assign(this, { ask, complain, select, showRows, showDid, going });
    this.items = [];
    $("past-run").addEventListener("change", () => this.open($("past-run").value));
    $("past-failed").addEventListener("change", () => this.steps());
    $("past-rows").addEventListener("click", async () => {
      const rows = await this.asked("rows", {});
      if (rows) showRows(this.run, rows);
    });
    const tree = $("past-tree");
    tree.addEventListener("click", ({ target }) => {
      const at = [...tree.children].indexOf(target.closest("[role=treeitem]"));
      if (at < 0) return;
      if (target.closest(".fold")) this.fold(this.items[at]);
      else this.choose(this.items[at]);
    });
    tree.addEventListener("keydown", (event) => {
      const at = this.items.indexOf(this.chosen);
      const item = this.items[at];
      const to = {
        ArrowDown: () => this.choose(this.items[at + 1]),
        ArrowUp: () => this.choose(this.items[at - 1]),
        Home: () => this.choose(this.items[0]),
        End: () => this.choose(this.items.at(-1)),
        ArrowRight: () => (item.holds && !item.isOpen ? this.fold(item) : this.choose(this.items[at + 1])),
        ArrowLeft: () => (item.isOpen ? this.fold(item) : this.choose(item.parent)),
        Enter: () => item.more && this.choose(item),
      }[event.key];
      if (!to || !item) return;
      event.preventDefault();
      to();
    });
  }

  /** Asks about the run that is shown. The answer is nothing if another is by then. */
  async asked(method, params) {
    const { run } = this;
    try {
      const answer = await this.ask(method, { run, ...params });
      return this.run === run ? answer : undefined;
    } catch (error) {
      this.complain(error.message);
    }
  }

  /** Lists the runs, and opens the latest one if there is a new one. */
  async list() {
    let runs;
    try {
      runs = await this.ask("runs");
    } catch (error) {
      return this.complain(error.message);
    }
    this.runs = runs;
    const going = this.going();
    $("past-run").replaceChildren(...runs.map((run) => make("option", { value: run.run }, about(run, run.run === going))));
    $("past").hidden = !runs.length;
    $("past-none").hidden = runs.length > 0;
    const isThere = runs.some(({ run }) => run === this.run);
    if (runs.length && (!isThere || runs[0].run !== this.latest)) await this.open(runs[0].run);
    else if (isThere) {
      $("past-run").value = this.run;
      // It may have ended since.
      this.say();
    }
    this.latest = runs[0]?.run;
  }

  async open(run) {
    this.run = run;
    $("past-run").value = run;
    const { ok, error } = this.say();
    $("past-failed").checked = ok === false && Boolean(error);
    $("past-step").replaceChildren();
    const [did] = await Promise.all([this.asked("did", {}), this.steps()]);
    if (did) this.showDid(run, $("past-run").selectedOptions[0]?.text ?? run, did);
  }

  /** Shows the error and the inputs of the run, and returns what is known of it. */
  say() {
    const about = this.runs.find((other) => other.run === this.run) ?? {};
    const { error, inputs } = about;
    const given = Object.entries(inputs ?? {}).map(([name, value]) => `${name}=${JSON.stringify(value)}`);
    $("past-said").replaceChildren(
      ...(error?.message ? [make("p", { class: "bad" }, error.message)] : []),
      ...(given.length ? [make("p", {}, `Inputs: ${given.join(", ")}`)] : []),
    );
    return about;
  }

  /** Shows the steps, and what failed last if only those that failed are shown. */
  async steps() {
    const { run } = this;
    this.items = await this.load(undefined, 0);
    if (this.run !== run) return;
    let last;
    if ($("past-failed").checked) {
      while ((last = (last ? this.items.filter((item) => item.parent === last) : this.items.filter((item) => !item.parent)).filter((item) => !item.more).at(-1))?.holds) {
        await this.fold(last, false);
      }
    }
    this.chosen = undefined;
    this.show();
    if (last) await this.choose(last, false);
  }

  async load(parent, from) {
    const answer = await this.asked("steps", { parent: parent?.n, from, failed: $("past-failed").checked });
    if (!answer) return [];
    const depth = parent ? parent.depth + 1 : 0;
    const items = answer.steps.map((step) => ({ ...step, depth, parent }));
    const next = from + items.length;
    if (next < answer.total) items.push({ more: next, text: `${answer.total - next} more`, depth, parent });
    return items;
  }

  async fold(item, isShown = true) {
    if (!item.holds) return;
    item.isOpen = !item.isOpen;
    if (item.isOpen) {
      const inner = await this.load(item, 0);
      const at = this.items.indexOf(item);
      if (at >= 0) this.items = this.items.toSpliced(at + 1, 0, ...inner);
    } else {
      const isIn = (other) => other && (other === item || isIn(other.parent));
      this.items = this.items.filter((other) => other === item || !isIn(other));
      if (!this.items.includes(this.chosen)) this.chosen = item;
    }
    if (isShown) this.show();
  }

  show() {
    const hadFocus = $("past-tree").contains(document.activeElement);
    this.chosen ??= this.items[0];
    $("past-tree").replaceChildren(...this.items.map((item, i) => {
      const before = this.items[i - 1];
      const isNew = item.position && item.position !== item.parent?.position && (before?.position !== item.position || before === item.parent);
      const element = make(
        "div",
        { role: "treeitem", class: item.outcome === "failed" || item.hasError ? "wrong" : undefined, "aria-level": item.depth + 1, "aria-selected": `${item === this.chosen}`, tabindex: item === this.chosen ? 0 : -1 },
        make("span", { class: "fold", "aria-hidden": "true" }, item.holds ? (item.isOpen ? "▾" : "▸") : ""),
        ...(isNew ? [make("span", { class: "word" }, item.position)] : []),
        make("span", { class: "id" }, item.text),
      );
      if (item.holds) element.setAttribute("aria-expanded", `${Boolean(item.isOpen)}`);
      element.style.setProperty("--depth", item.depth);
      return element;
    }));
    if (hadFocus) this.focus();
  }

  focus() {
    const item = $("past-tree").querySelector("[aria-selected=true]");
    item?.focus();
    item?.scrollIntoView({ block: "nearest" });
  }

  async choose(item, takesFocus = true) {
    if (!item) return;
    if (item.more) {
      const more = await this.load(item.parent, item.more);
      const at = this.items.indexOf(item);
      if (at < 0 || !more.length) return;
      this.items = this.items.toSpliced(at, 1, ...more);
      item = more[0];
    }
    this.chosen = item;
    // Only what changes, since there can be thousands.
    const elements = $("past-tree").children;
    if (elements.length !== this.items.length) this.show();
    else {
      this.items.forEach((other, i) => {
        const isChosen = other === item;
        if (elements[i].getAttribute("aria-selected") === `${isChosen}`) return;
        elements[i].setAttribute("aria-selected", isChosen);
        elements[i].tabIndex = isChosen ? 0 : -1;
      });
    }
    if (takesFocus) this.focus();
    await this.about(item.n);
  }

  /** Goes to a step of a run by its number, such as the one that a value came from. */
  async goTo(run, n) {
    if (!this.runs?.some((other) => other.run === run)) await this.list();
    if (this.run !== run) await this.open(run);
    await this.about(n);
  }

  /** Shows all about a step that ran. */
  async about(n) {
    const wanted = (this.wanted = {});
    const answer = await this.asked("event", { n });
    if (!answer || this.wanted !== wanted) return;
    const { event, text, screenshot, html, log } = answer;
    const { error, facts, step } = event;
    const parts = [make("p", {}, make("strong", {}, text), " ", button(step, `Select ${step} in the bot`, () => this.select(step)))];
    if (error) parts.push(make("p", { class: "bad" }, error.message));
    if (screenshot) {
      const bytes = Uint8Array.from(atob(screenshot), (c) => c.charCodeAt(0));
      const url = URL.createObjectURL(new Blob([bytes], { type: "image/png" }));
      const image = make("img", { src: url, alt: "The page as it was" });
      image.addEventListener("load", () => URL.revokeObjectURL(url));
      parts.push(image);
    }
    const more = (title, text, isOpen) => make("details", { open: isOpen }, make("summary", {}, title), make("pre", {}, text));
    if (facts) parts.push(more("What it did", JSON.stringify(facts, null, 2), true));
    if (error) parts.push(more("The error", JSON.stringify(error, null, 2), !screenshot));
    if (html) parts.push(more("The page's HTML", html));
    if (log) parts.push(more("Requests and console", JSON.stringify(log, null, 2)));
    $("past-step").replaceChildren(...parts);
  }
}
