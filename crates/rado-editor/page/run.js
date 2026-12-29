// Running and debugging (EDT-7 to EDT-9). The run itself is in rado; this shows it and passes on what the person asks
// for.

import { After, originOf } from "./after.js";
import { shorten, walkCells, written } from "./cells.js";
import { button, make } from "./make.js";
import { isFlow, say } from "./model.js";
import { chooseTab, walkTabs } from "./tabs.js";

const $ = (id) => document.getElementById(id);

/** How many rows are shown, as in rado. */
const ROWS = 1000;
const LINES = 300;
const sizeOf = (bytes) => (bytes < 1000 ? `${bytes} bytes` : bytes < 1e6 ? `${(bytes / 1000).toFixed(1)} kB` : `${(bytes / 1e6).toFixed(1)} MB`);

/** The keys of a failed or absorbed step's error that say most. */
const about = (error) => [error.step && `${error.step}${error.position ? ` in ${placeIn(error)}` : ""}`, error.message].filter(Boolean).join(": ");

const prefixed = (prefix, values) => Object.fromEntries(Object.entries(values).map(([name, value]) => [`${prefix}.${name}`, value]));

/** Names and their values, or what to say if there are none. */
const listOf = (values, none) => {
  const all = Object.entries(values ?? {});
  if (!all.length) return make("p", { class: "help" }, none);
  return make("dl", {}, ...all.flatMap(([name, value]) => [make("dt", {}, name), make("dd", {}, written(value))]));
};

/** Where it was. Rows of a flow are counted from 1, as in the tables. */
export const placeIn = ({ position }) => (isFlow() ? position.replace(/^row (\d+)$/, (_, n) => `row ${Number(n) + 1}`) : position);

export class Run {
  /**
   * `ask` asks rado; `ready` is awaited before it is asked to run anything, so that it has the latest bot; `selected`
   * is the selected step, if one is; `wrong` says why a flow cannot run, if so; `gives` is whether a step of the bot gives out rows; `select` selects one by its id, and `typeOf` says of which type it is; `past` shows runs that are over; `openStep` opens the bot of a stage at a step.
   */
  constructor({ ask, complain, ready, wrong, gives, selected, select, typeOf, tree, past, openStep }) {
    Object.assign(this, { ask, complain, ready, wrong, gives, selected, select, typeOf, tree, past, openStep });
    this.after = new After({ ask, openStep });
    this.now = { state: "none" };
    this.breakpoints = [];
    this.last = { steps: {} };
    this.columns = [];
    this.view("rows");

    $("run-bar").addEventListener("click", ({ target }) => {
      const { start, command } = target.closest("button")?.dataset ?? {};
      if (start !== undefined) {
        if ($("starts").popover) $("starts").hidePopover();
        this.start(start);
      }
      else if (command) this.go(command);
    });
    $("views").addEventListener("click", ({ target }) => target.dataset.view && this.view(target.dataset.view));
    walkTabs($("views"), (tab) => this.view(tab.dataset.view));
    document.addEventListener("keydown", (event) => {
      const name = `${event.shiftKey ? "Shift+" : ""}${event.key}`;
      const paused = this.now.state === "paused";
      const keys = {
        F8: () => (paused && !this.isAtEnd() ? this.go("continue") : this.canStart() && this.start("")),
        F10: () => paused && this.go("over"),
        F11: () => paused && this.go("step"),
        F9: () => paused && $("pick").click(),
        "Shift+F11": () => paused && this.go("out"),
      };
      if (!keys[name] || event.ctrlKey || event.altKey || document.querySelector("dialog[open]") || $("bot").hidden) return;
      event.preventDefault();
      keys[name]();
    });

    for (const [opened, by] of [["starts", "again"], ["session", "session-file"], ["store", "store-file"]]) {
      $(opened).addEventListener("toggle", ({ newState }) => {
        if (newState !== "open") return;
        const [box, { width }] = [$(by).getBoundingClientRect(), $(opened).getBoundingClientRect()];
        Object.assign($(opened).style, { top: `${box.bottom + 4}px`, left: `${Math.max(8, Math.min(box.left, innerWidth - width - 8))}px` });
      });
    }
    $("saved-files").addEventListener("click", () => this.view("files"));
    $("files").addEventListener("click", ({ target }) => {
      const path = target.closest("button")?.dataset.path;
      if (path) this.showFile(path);
    });
    $("session").addEventListener("submit", async (event) => {
      event.preventDefault();
      try {
        await this.ask("session", { file: $("session-path").value.trim() });
        $("session").hidePopover();
      } catch (error) {
        $("session-said").textContent = error.message;
      }
    });
    $("store").addEventListener("submit", (event) => {
      event.preventDefault();
      this.store("store", { file: $("store-path").value.trim() });
    });
    const sure = (isAsked) => {
      $("store-sure").hidden = !isAsked;
      $("store-empty").hidden = isAsked;
      $(isAsked ? "store-keep" : "store-empty").focus();
    };
    $("store-empty").addEventListener("click", () => sure(true));
    $("store-keep").addEventListener("click", () => sure(false));
    $("store-forget").addEventListener("click", async () => {
      await this.store("emptyStore");
      sure(false);
    });
    $("past-did").querySelector("button").addEventListener("click", () => {
      this.older = undefined;
      this.follow();
    });
    $("pick").addEventListener("click", () => this.command("pick", { on: !this.now.picking }));
    $("form").addEventListener("focusin", ({ target }) => this.showMatches(target, 0));
    $("form").addEventListener("input", ({ target }) => this.showMatches(target, 150));
    const find = () => this.attempt("find", () => ({ selector: this.typedSelector() }));
    document.querySelector("[data-command=find]").addEventListener("click", find);
    $("find").addEventListener("keydown", ({ key }) => key === "Enter" && find());
    document.querySelector("[data-command=run]").addEventListener("click", () =>
      this.attempt("run", () => ({ step: JSON.parse($("try-step").value) })));
    $("take-step").addEventListener("click", () => {
      const step = this.selected();
      if (step) $("try-step").value = JSON.stringify(step, null, 2);
    });

    $("break-errors").addEventListener("change", ({ target }) => this.command(target.checked ? "break" : "clear", { errors: true }));
    $("break-add").addEventListener("submit", (event) => {
      event.preventDefault();
      const at = event.target.elements.at.value.trim();
      const id = this.selected()?.id;
      if (!id) return complain("Select a step first");
      this.command("break", at ? { id, at } : { id });
    });

    walkCells($("rows"), (cell) => this.choose(cell));
    $("save-rows").addEventListener("click", ({ target }) => target.dataset.format && this.saveRows(target.dataset.format));
  }

  view(name) {
    chooseTab($("views"), (tab) => tab.dataset.view === name);
    for (const panel of document.querySelectorAll("[data-panel]")) panel.hidden = panel.dataset.panel !== name;
    this.offerFiles();
    if (name === "values") this.findFiles();
    if (name === "after") this.after.show(this.selected()?.id);
    if (name === "past" && this.past) this.past.list();
  }

  /** Another stage of a flow is selected. Its rows show, unless the person looks at something else. */
  follows(id, hasRun) {
    if (!hasRun && this.followed === id) return;
    this.followed = id;
    $("views").querySelector("[data-view=after]").textContent = id ? `After ${id}` : "After the stage";
    if (!$("after-panel").hidden) this.after.show(id);
    else if (id && hasRun && !document.querySelector("[data-panel=rows]").hidden) this.view("after");
  }

  /** Offers the files that are there now for inputs. */
  async findFiles() {
    if (!$("input-files")) return;
    const found = await this.ask("inputFiles").catch(() => []);
    $("input-files")?.replaceChildren(...found.map((value) => make("option", { value })));
  }

  /** Runs until the selected step is next, by starting the bot unless it is paused. */
  toSelected() {
    if (this.canRunTo()) (this.now.state === "paused" ? this.go("to") : this.start("to"));
  }

  canRunTo() {
    const { state, place } = this.now;
    return state === "paused" ? place.reason !== "end" : state !== "starting" && state !== "running";
  }

  /** Whether all steps ran, and the page is still there. */
  isAtEnd() {
    const { state, place, next } = this.now;
    return state === "paused" && place.reason === "end" && !next;
  }

  // Asking.

  canStart() {
    return this.now.state !== "starting";
  }

  async start(how) {
    this.entering = undefined;
    try {
      const id = this.selected()?.id;
      if (how === "to" && !id) throw new Error("Select a step first");
      await this.ready();
      if (isFlow()) {
        const wrong = this.wrong();
        if (wrong) throw new Error(wrong);
        const rows = Number($("try-rows").value);
        await this.ask("run", how === "try" ? { try: rows } : {});
        return this.complain("");
      }
      await this.ask("run", { ...(how === "to" ? { to: id } : { paused: how === "paused" }), full: $("keep-pages").checked });
      this.complain("");
    } catch (error) {
      this.complain(error.message);
    }
  }

  /** Runs the bot anew until it is in the step `id`. */
  async enter(id) {
    // Noted first, since the run can be there before the answer is.
    this.entering = { id, isStarted: false };
    try {
      await this.ask("run", { to: id, full: $("keep-pages").checked });
      this.complain("");
    } catch (error) {
      this.entering = undefined;
      this.complain(error.message);
    }
  }

  /** Runs the bot to where its step `id` failed, `at` a place in its loops. */
  async toFailure(id, at) {
    this.entering = undefined;
    try {
      await this.ready();
      await this.ask("run", { to: id, at, failed: true, full: $("keep-pages").checked });
    } catch (error) {
      this.complain(error.message);
    }
  }

  /** Lets the run go on. */
  async go(name) {
    const id = this.selected()?.id;
    if (name === "to" && !id) return this.complain("Select a step first");
    // What was typed for the failed step is what is tried again.
    if (name !== "stop" && name !== "pause") await this.ready();
    await this.command(name, name === "to" ? { id } : {});
  }

  async command(name, params = {}) {
    try {
      const answer = await this.ask("command", { name, params });
      this.complain("");
      return answer;
    } catch (error) {
      this.complain(error.message);
      this.showBreakpoints();
    }
  }

  /** Tries a selector or a step, and shows what it did. */
  async attempt(name, params) {
    $("tried").textContent = "...";
    try {
      $("tried").textContent = JSON.stringify(await this.ask("command", { name, params: params() }), null, 2);
    } catch (error) {
      $("tried").textContent = error.message;
    }
    if (name === "run") this.showHere();
  }

  /** Shows what a selector that is being typed matches, and outlines it (EDT-6). */
  showMatches(input, wait) {
    clearTimeout(this.counting);
    for (const old of $("form").querySelectorAll(".matches")) if (old.previousElementSibling !== input.closest(".item")) old.remove();
    if (input.dataset.selector === undefined || this.now.state !== "paused") return;
    this.counting = setTimeout(async () => {
      const selector = input.value;
      const text = selector.trim() ? await this.matches(selector) : "";
      if (input.value !== selector || !input.isConnected) return;
      const item = input.closest(".item");
      let shown = item.nextElementSibling;
      if (!shown?.classList.contains("matches")) item.after((shown = make("p", { class: "matches", role: "status" })));
      shown.textContent = text;
    }, wait);
  }

  /** How many elements a selector matches where the run is, for people. */
  async matches(selector) {
    try {
      const { matched, message } = await this.ask("command", { name: "find", params: { selector } });
      return matched ? `Matches ${matched} here` : `${message[0].toUpperCase()}${message.slice(1)}`;
    } catch (error) {
      return error.message;
    }
  }

  typedSelector() {
    const text = $("find").value.trim();
    return /^[[{]\s*["{]/.test(text) ? JSON.parse(text) : text;
  }

  // Showing.

  /** The state of the run. */
  show(now) {
    const was = this.now;
    this.now = now;
    const { state, place, summary } = now;
    const isPaused = state === "paused";
    const isGoing = isPaused || state === "running";
    const failed = isPaused && place.reason === "error";
    // A step often takes no time, and buttons that go and come back at once would only flicker.
    clearTimeout(this.waiting);
    if (was.state === "paused" && state === "running") {
      this.inBar = $("run-bar").contains(document.activeElement) ? document.activeElement : undefined;
      this.standIn = undefined;
      for (const element of $("run-bar").querySelectorAll("[data-command]:not([data-command=stop]), #pick")) element.disabled = true;
      this.waiting = setTimeout(() => this.showBar(), 300);
    } else {
      this.showBar();
    }
    for (const name of ["find", "run"]) document.querySelector(`[data-panel] button[data-command=${name}]`).disabled = !isPaused;
    $("pick").setAttribute("aria-pressed", Boolean(now.picking));
    $("screen").classList.toggle("picking", Boolean(now.picking));
    this.sayState();
    $("run-state").classList.toggle("bad", state === "failed" || Boolean(failed || summary?.error));
    if (state === "failed" && was.state !== "failed" && $("values").children.length) this.view("values");
    if (isFlow() && summary?.rows && !this.columns.length) {
      $("origin").textContent = "The rows are empty, since the flow has no fields under Output.";
    }
    this.sayNone();
    if (state === "starting") $("log").replaceChildren();
    // The steps show what it does from now on.
    if (isGoing || state === "starting") this.older = undefined;
    this.follow();
    // The run before may still tell something.
    if (this.entering && state === "starting") this.entering.isStarted = true;
    if (this.entering?.isStarted && isPaused) {
      const { id } = this.entering;
      this.entering = undefined;
      if (id === place.step && place.reason === "step") this.command("step");
    }
    // It ended here, and is not only shown again.
    if (isFlow() && was.state === "running" && was.id === now.id && summary?.error?.step && !$("form").contains(document.activeElement)) this.select(summary.error.step);
    if (isPaused) {
      // At the end, only a step that was just picked and run moves the place. It is selected already, and by now
      // the person may have chosen another.
      const isMoved = was.place?.step !== place.step && !(was.place?.reason === "end" && place.reason === "end");
      const isNew = was.state !== "paused" || isMoved || was.place.position !== place.position;
      if (isNew && !$("form").contains(document.activeElement)) this.select(place.step);
      this.showHere();
    } else {
      this.asked = undefined;
      for (const box of document.querySelectorAll("#here section > div")) box.replaceChildren();
    }
    $("here").hidden = !isPaused;
    $("here-none").hidden = isPaused;
    this.sayEmpty();
  }

  sayState() {
    const { state, place, next, total, stale, errors, summary, tried: most } = this.now;
    const text = {
      none: () => (isFlow() ? "Not run yet" : "Not run yet. Choose Run to open the site"),
      starting: () => "Starting",
      running: () => (most ? `Trying the first ${most} rows of each source` : "Running"),
      paused: () => {
        const where = `${place.step}${place.position ? ` in ${place.position}` : ""}`;
        if (place.error) {
          const { code, message, facts } = place.error;
          const isSome = (code === "not_found" || code === "invalid_value") && facts?.field && place.position && this.typeOf(place.step) === "extract";
          return `Failed at ${where}: ${message}${isSome ? `. If only some have ${facts.field}, tick optional for it and retry` : ""}`;
        }
        if (place.reason === "inside") return `Paused inside ${where}`;
        if (this.isAtEnd()) return `All steps ran: ${total.toLocaleString("en")} row${total === 1 ? "" : "s"}${stale ? "" : ". Pick can add more"}`;
        return `Paused before ${next ?? where}`;
      },
      ended: () => {
        const rows = `${summary.rows} row${summary.rows === 1 ? "" : "s"} in ${summary.seconds} s`;
        const tried = summary.tried ? `Tried with ${summary.tried} rows of each source. ` : "";
        const absorbed = summary.absorbed ? `, ${summary.absorbed} errors absorbed` : "";
        if (summary.error) return `${tried}Failed at ${about(summary.error)} (${rows}${absorbed})`;
        if (summary.interrupted) return `${tried}Ended early: ${summary.closed} (${rows}${absorbed})`;
        return `${tried}Ended${summary.message ? `: ${summary.message}` : ""} (${rows}${absorbed})`;
      },
      failed: () => `Did not start: ${errors.map(about).join("; ")}`,
    }[state]();
    $("run-state").textContent = stale ? `${text}. This run has the bot as it was before, since ${stale}. Your changes are saved: run it again to use them` : text;
  }

  /** Says where the rows of a flow ended, if none came through. */
  sayNone() {
    const { state, summary } = this.now;
    if (!isFlow() || state !== "ended" || summary.rows || summary.error || summary.interrupted) return;
    const last = Object.entries(this.last?.steps ?? {}).find(([, { came, went }]) => came > 0 && went === 0);
    if (!last) return;
    const [id, { came }] = last;
    const isTooFew = summary.tried && this.typeOf(id) === "join";
    const rows = came === 1 ? "The row that came" : `All ${came.toLocaleString("en")} rows that came`;
    $("origin").textContent = `${rows} to ${id} ended there${this.typeOf(id) === "store" ? ": nothing is new since the last run" : ""}.${isTooFew ? " The first rows of the two sources may not be about the same things. Try with more, or choose Run." : ""}`;
  }

  /** What the steps of the run did by now. */
  setDid(did) {
    this.last = did;
    this.sayNone();
    this.sayEmpty();
    this.follow();
    if (isFlow()) this.after.soon();
  }

  /** Whether a run is under way, also if it is paused. */
  isGoing() {
    return ["starting", "running", "paused"].includes(this.now.state);
  }

  /** Shows on the steps what they did in a run that is over, unless one is under way. */
  showDid(run, name, did) {
    if (this.isGoing()) return;
    this.older = run === this.now.id ? undefined : { name, did };
    this.follow();
  }

  /** Shows a run on the steps (EDT-14). */
  follow() {
    const { older, last, now: { state, place } } = this;
    $("past-did").hidden = !older;
    if (older) {
      $("past-did").firstElementChild.textContent = `On the steps: the run of ${older.name}`;
      return this.tree.follow({ steps: older.did.steps });
    }
    if (state !== "paused") return this.tree.follow({ steps: last.steps, current: state === "running" ? last.at : undefined });
    const { steps } = last;
    const { step, error } = place;
    // It has not ended yet, as it can be tried again.
    const failed = error && { [step]: { ...steps[step], failed: 1, error: error.message } };
    this.tree.follow({ steps: { ...steps, ...failed }, current: step, isPaused: true });
  }

  /** Shows the buttons for what can be done now, and no others (EDT-15). */
  showBar() {
    const { state, place } = this.now;
    const isPaused = state === "paused";
    const isGoing = isPaused || state === "running";
    const failed = isPaused && place.reason === "error";
    // A button that is disabled or hidden loses the keyboard, which is then on its stand-in or nowhere.
    const active = document.activeElement;
    const isMoved = ![this.inBar, this.standIn ?? document.body].includes(active);
    const had = isMoved ? active : (this.inBar ?? active);
    this.inBar = this.standIn = undefined;
    const can = { stop: isGoing, pause: state === "running" && !isFlow(), retry: failed, skip: failed };
    const isAtEnd = this.isAtEnd();
    can.continue = isPaused && !isAtEnd;
    for (const name of ["step", "over", "out"]) can[name] = isPaused && place.reason !== "end";
    $("run-bar").querySelector("[data-command=continue]").classList.toggle("main", !failed);
    for (const element of $("run-bar").querySelectorAll("[data-command], #pick")) {
      element.hidden = !(can[element.dataset.command] ?? isPaused);
      element.disabled = false;
    }
    // While there is a run, the other ways to start one are in a menu.
    const starts = $("starts");
    $("rerun").hidden = $("again").hidden = !isGoing;
    $("rerun").classList.toggle("main", isAtEnd);
    if (isGoing) starts.popover = "auto";
    else starts.removeAttribute("popover");
    // A flow has no such menu, as its run cannot be paused and looked at first.
    starts.hidden = state === "starting" || (isGoing && isFlow());
    // Whoever uses the keyboard goes on from there.
    if (!$("run-bar").contains(had)) return;
    if (had.checkVisibility()) return had.focus();
    const standIn = [...$("run-bar").querySelectorAll("button:not([data-command=stop])")].find((button) => button.checkVisibility());
    standIn?.focus();
    // Once the run pauses, the keyboard goes back.
    if (state === "running") [this.inBar, this.standIn] = [had, standIn];
  }

  /** Where the run is paused: the element, the row and the variables. */
  async showHere() {
    const asked = (this.asked = {});
    const lists = {
      where: ({ step, position, url, element }) => [listOf({
        step,
        ...(position && { in: position }),
        page: url,
        ...(element && { element: element.gone ? "is not in the page any more" : element.html }),
      })],
      row: (row) => [listOf(row, "Nothing is in the row yet.")],
      vars: ({ vars, inputs }) => [listOf({ ...prefixed("var", vars), ...prefixed("input", inputs) }, "There are none.")],
    };
    for (const box of document.querySelectorAll("#here [data-command]")) {
      const { command } = box.dataset;
      let shown;
      try {
        shown = lists[command](await this.ask("command", { name: command, params: {} }));
      } catch (error) {
        shown = [error.message];
      }
      // It went on meanwhile.
      if (this.asked !== asked) return;
      box.lastElementChild.replaceChildren(...shown);
    }
  }

  log({ text, bad }) {
    $("log").append(make("li", { class: bad ? "bad" : undefined }, text));
    while ($("log").children.length > LINES) $("log").firstChild.remove();
  }

  // Rows.

  /** Shows other rows. `run` is the run they are of, if that is not the last one. */
  allRows({ total, rows }, run) {
    this.rowsOf = run;
    this.columns = [];
    this.rows = [];
    $("rows").tBodies[0].replaceChildren();
    $("rows").tHead.replaceChildren();
    $("origin").textContent = "";
    this.count(total);
    if (rows.length) this.moreRows({ total, rows });
    this.sayEmpty();
  }

  /** Says why there are no rows, unless something else does already. */
  sayEmpty() {
    const { state, summary } = this.now;
    const isOld = this.rowsOf !== undefined;
    const isSaid = this.rows?.length || (!isOld && $("origin").textContent);
    const text = () => {
      if (isOld) return "That run gave no rows.";
      if (!isFlow() && !this.gives()) return "No step gives out a row yet. Pick can add one while the run is paused, or add the step emit after those that read something.";
      if (state === "starting" || state === "running" || (state === "paused" && !this.isAtEnd())) return "No rows yet.";
      if (state === "paused" || (state === "ended" && !summary.error)) return "The run gave no rows.";
      return state === "ended" ? "The run failed before it gave a row." : say("Run fills this with the rows of the bot.");
    };
    const said = isSaid ? "" : text();
    // A screen reader reads it again each time that it is set.
    if ($("rows-none").textContent !== said) $("rows-none").textContent = said;
    $("rows-none").hidden = !said;
  }

  count(total) {
    const tab = $("views").querySelector("[data-view=rows]");
    tab.textContent = total ? `Rows (${total})` : "Rows";
    $("save-rows").hidden = !total;
  }

  /** Downloads all rows of the run that is shown, also those that the table has no room for (EDT-9). */
  async saveRows(format) {
    const { state } = this.now;
    const isOver = this.rowsOf !== undefined || state === "ended" || this.isAtEnd();
    const name = `${$("file").textContent.split(/[\\/]/).at(-1).replace(/\.json$/i, "")}-rows.${format}`;
    try {
      const { total, text } = await this.ask("rowsFile", { run: this.rowsOf ?? this.now.id, format });
      const url = URL.createObjectURL(new Blob([text]));
      make("a", { href: url, download: name }).click();
      // The browser takes it a moment later.
      setTimeout(() => URL.revokeObjectURL(url), 60_000);
      this.complain("");
      this.chosen = undefined;
      $("origin").textContent = `Your browser saves ${total.toLocaleString("en")} row${total === 1 ? "" : "s"} as ${name}.${isOver ? "" : " The run is not over, so there may be more."}`;
    } catch (error) {
      this.complain(error.message);
    }
  }

  /** Shows the rows of a run that is over. */
  showRows(run, rows) {
    this.allRows(rows, run);
    $("origin").textContent = `The rows of ${run}. Those of the next run take their place.`;
    this.view("rows");
  }

  /** New rows of the run under way. */
  newRows(rows) {
    // Not among those of another run.
    if (this.rowsOf === undefined) this.moreRows(rows);
    // A step that was picked at the end can give some.
    this.now.total = rows.total;
    if (this.isAtEnd()) this.sayState();
  }

  moreRows({ total, rows }) {
    this.count(total);
    $("rows-none").hidden = true;
    const box = $("rows-box");
    const isAtEnd = box.scrollTop + box.clientHeight >= box.scrollHeight - 4;
    this.rows = [...this.rows, ...rows].slice(-ROWS);
    const known = new Set(this.columns);
    for (const { row } of rows) for (const name of Object.keys(row)) known.add(name);
    const body = $("rows").tBodies[0];
    if (known.size !== this.columns.length) {
      this.columns = [...known];
      $("rows").tHead.replaceChildren(make("tr", {}, make("th", { scope: "col" }, "#"), ...this.columns.map((name) => make("th", { scope: "col" }, name))));
      body.replaceChildren(...this.rows.map((row) => this.line(row)));
    } else {
      body.append(...rows.slice(-ROWS).map((row) => this.line(row)));
      while (body.children.length > ROWS) body.firstChild.remove();
    }
    if (!body.querySelector("[tabindex='0']")) body.querySelector("td")?.setAttribute("tabindex", 0);
    if (isAtEnd) box.scrollTop = box.scrollHeight;
  }

  line({ number, row }) {
    const cells = this.columns.map((name) => make("td", { tabindex: -1 }, name in row ? shorten(written(row[name])) : ""));
    return make("tr", { "data-row": number }, make("th", { scope: "row" }, `${number}`), ...cells);
  }

  /** Shows where a value came from. */
  async choose(cell) {
    const row = Number(cell.parentElement.dataset.row);
    const field = this.columns[cell.cellIndex - 1];
    const chosen = (this.chosen = {});
    if (isFlow()) {
      const said = await originOf(this.ask, { run: this.now.id, row, field }, this.openStep);
      if (this.chosen === chosen) $("origin").replaceChildren(`${field} of row ${row}: `, ...said);
      return;
    }
    let shown;
    try {
      const origins = await this.ask("origin", { run: this.rowsOf ?? this.now.id, row, field });
      shown = origins.flatMap(({ n, step, position, selector }) => [
        button(step, `Select ${step}`, () => this.select(step)),
        `${position ? ` in ${position}` : ""}${selector ? ` with ${written(selector)}` : ""} `,
        button("What it did", `Show what ${step} did in the run`, () => {
          this.view("past");
          this.past.goTo(this.rowsOf ?? this.now.id, n);
        }),
        " ",
      ]);
      if (!origins.length) shown = ["no step set it"];
    } catch (error) {
      shown = [error.message];
    }
    if (this.chosen === chosen) $("origin").replaceChildren(`${field} of row ${row}: `, ...shown);
  }

  // Files.

  /** Shows the files of another run. */
  setFiles(files) {
    $("files").replaceChildren();
    $("file-shown").replaceChildren();
    this.moreFiles(files);
  }

  moreFiles({ total, files }) {
    const list = $("files");
    list.append(...files.map(({ path, bytes }) => {
      const name = path.slice(path.indexOf("/") + 1);
      return make("li", {}, make("button", { type: "button", "data-path": path }, name), ` ${sizeOf(bytes)}`);
    }));
    while (list.children.length > ROWS) list.firstChild.remove();
    list.start = Math.max(total - list.children.length, 0) + 1;
    $("files-none").hidden = total > 0;
    $("saved-files").hidden = !total;
    $("saved-files").textContent = `${total} file${total === 1 ? "" : "s"}`;
    $("views").querySelector("[data-view=files]").textContent = total ? `Files (${total})` : "Files";
    this.offerFiles();
  }

  /** Has a tab for the files if there are some, or while the person looks at it. */
  offerFiles() {
    $("views").querySelector("[data-view=files]").hidden = !$("files").children.length && document.querySelector("[data-panel=files]").hidden;
  }

  /** Shows a picture that was saved, or where another file is. */
  async showFile(path) {
    const wanted = (this.wanted = {});
    let shown;
    try {
      const { at, type, data } = await this.ask("saved", { path });
      shown = [make("p", {}, "It is ", make("code", {}, at))];
      if (data) {
        const url = URL.createObjectURL(new Blob([Uint8Array.from(atob(data), (c) => c.charCodeAt(0))], { type }));
        const image = make("img", { src: url, alt: path.slice(path.indexOf("/") + 1) });
        for (const event of ["load", "error"]) image.addEventListener(event, () => URL.revokeObjectURL(url));
        shown.push(image);
      }
    } catch (error) {
      shown = [error.message];
    }
    if (this.wanted === wanted) $("file-shown").replaceChildren(...shown);
  }

  /** Asks for something about the file of `store`, and says there what is wrong. */
  async store(method, params = {}) {
    try {
      await this.ask(method, params);
    } catch (error) {
      $("store-said").textContent = error.message;
    }
  }

  setStore({ isNeeded, file, rows, error }) {
    const [open, input] = [$("store-file"), $("store-path")];
    open.hidden = !isNeeded;
    if (!isNeeded) return $("store").matches(":popover-open") && $("store").hidePopover();
    const count = `${rows} row${rows === 1 ? "" : "s"}`;
    open.textContent = `Store: ${file.split(/[\\/]/).at(-1)} ▾`;
    if (document.activeElement !== input) input.value = file;
    $("store-said").textContent = error ?? (rows === null ? "There is no such file yet. \"Run\" makes it." : `It has ${count}.`);
    $("store-empty").disabled = !rows;
    $("store-sure").firstElementChild.textContent = `Forget ${rows === 1 ? "the row" : `all ${count}`}? Everything is new for the next run then.`;
  }

  /** Whether the bot keeps logins, and in which file. */
  setSession({ isNeeded, file, why }) {
    const [open, input] = [$("session-file"), $("session-path")];
    open.hidden = !isNeeded;
    open.textContent = file ? `Session: ${file.split(/[\\/]/).at(-1)} ▾` : "Session file ▾";
    if (document.activeElement !== input) input.value = file ?? "";
    input.disabled = $("session").querySelector("button").disabled = Boolean(why);
    $("session-said").textContent = why ?? "";
    if (!isNeeded && $("session").matches(":popover-open")) $("session").hidePopover();
  }

  // Breakpoints.

  toggle(id) {
    const all = this.breakpoints.filter((breakpoint) => breakpoint.id === id);
    if (!all.length) return this.command("break", { id });
    for (const breakpoint of all) this.clear(breakpoint);
  }

  clear({ id, at }) {
    return this.command("clear", at ? { id, at } : { id });
  }

  setBreakpoints({ breakpoints, errors }) {
    this.breakpoints = breakpoints;
    this.atErrors = errors;
    this.showBreakpoints();
  }

  showBreakpoints() {
    this.tree.mark({ breaks: new Set(this.breakpoints.map(({ id }) => id)) });
    $("break-errors").checked = this.atErrors;
    $("break-list").replaceChildren(...this.breakpoints.map((breakpoint) => {
      const text = `${breakpoint.id}${breakpoint.at ? ` ${breakpoint.at}` : ""}`;
      const remove = button("Remove", `Remove the breakpoint ${text}`, () => this.clear(breakpoint));
      remove.dataset.command = "clear";
      return make("li", {}, make("code", {}, text), " ", remove);
    }));
  }

  // Values.

  setValues(values) {
    const { id, value: typed } = document.activeElement ?? {};
    $("values").replaceChildren(...(values ?? []).map(({ name, type, secret, given, fromEnvironment, value }) => {
      const input = make("input", {
        id: `value:${name}`,
        type: secret ? "password" : "text",
        autocomplete: secret ? "new-password" : "off",
        spellcheck: "false",
        placeholder: secret ? (given ? "typed, not shown" : fromEnvironment ? "from the environment" : "not given") : type === "file" ? "the path of a file" : "as the bot has it",
      });
      if (given && !secret) input.value = written(value);
      if (type === "file") input.setAttribute("list", "input-files");
      const give = (value) => this.ask("value", { name, value }).then(() => this.complain(""), (error) => this.complain(error.message));
      input.addEventListener("change", () => {
        const text = input.value;
        // It is kept nowhere in the page.
        if (secret) input.value = "";
        if (text || !secret) give(text === "" ? null : text);
      });
      const forget = given ? button("Forget", `Forget the value of ${name}`, () => give(null)) : undefined;
      return make("div", { class: "line" }, make("label", { for: input.id }, name), input, make("span", { class: "help" }, secret ? `${type}, secret` : type), forget);
    }));
    // Those in the folder of the flow or bot. Any other can be typed.
    if (values?.some(({ type }) => type === "file")) {
      $("values").append(make("datalist", { id: "input-files" }));
      this.findFiles();
    }
    const again = id?.startsWith("value:") && $(id);
    if (again) {
      if (typed) again.value = typed;
      again.focus();
    }
    if (!values?.length) $("values").append(make("p", {}, say("The bot has no inputs. They are added under Inputs, beside Step.")));
  }
}
