// The rows after a stage of a flow, compared with those that came to it (EDT-23).

import { button, make } from "./make.js";
import { shorten, walkCells, written } from "./cells.js";

const $ = (id) => document.getElementById(id);
/** How often they are asked for while the flow runs. */
const PAUSE = 1000;

const count = (n) => `${n.toLocaleString("en")} row${n === 1 ? "" : "s"}`;
const list = (names) => names.join(", ");

/** Buttons that lead to the steps that read a value, each once. */
export function stepsOf(origins, openStep) {
  const seen = new Set();
  return origins.flatMap(({ steps }) => steps).flatMap(({ stage, row, bot, step }) => {
    const text = `Open ${step} in ${bot}`;
    if (seen.has(`${stage} ${text}`)) return [];
    seen.add(`${stage} ${text}`);
    return [" ", button(text, `${text}, the bot of ${stage}`, () => openStep(stage, step, row))];
  });
}

export class After {
  /** `ask` asks rado; `openStep` opens the bot of a stage at a step, with the row that it was for. */
  constructor({ ask, openStep }) {
    Object.assign(this, { ask, openStep });
    this.shown = "";
    $("after-compare").addEventListener("change", ({ target }) => $("after").classList.toggle("plain", !target.checked));
    walkCells($("after"), (cell) => this.choose(cell));
  }

  /** Shows those of a stage, or of the last one again. */
  async show(stage = this.stage) {
    const isOther = stage !== this.stage;
    this.stage = stage;
    if (isOther) this.clear();
    if (!stage) return;
    const asked = (this.asked = {});
    const found = await this.ask("after", { stage }).catch(({ message }) => ({ message }));
    // Another may have been chosen meanwhile. What is there already stays, with what is selected in it.
    const text = JSON.stringify(found);
    if (this.asked !== asked || text === this.shown) return;
    this.draw(found);
    this.shown = text;
  }

  /** The flow or its inputs were changed. Several things tell of the same change. */
  again() {
    clearTimeout(this.changed);
    this.changed = setTimeout(() => $("after-panel").hidden || this.show(), 50);
  }

  /** While the flow runs, there is more now and then. */
  soon() {
    this.waiting ??= setTimeout(() => {
      this.waiting = undefined;
      if (!$("after-panel").hidden) this.show();
    }, PAUSE);
  }

  clear() {
    this.shown = "";
    this.found = undefined;
    $("after").tHead.replaceChildren();
    $("after").tBodies[0].replaceChildren();
    for (const id of ["after-said", "after-old", "after-origin"]) $(id).textContent = "";
    $("after-compare").parentElement.hidden = true;
    $("after-box").scrollTo(0, 0);
  }

  draw(found) {
    const { scrollTop, scrollLeft } = $("after-box");
    this.clear();
    if (found.message) return void ($("after-said").textContent = found.message);
    this.found = found;
    const { rows, dropped, came } = found;
    const added = new Set(rows.flatMap((row) => row.new ?? []));
    const changed = new Set(rows.flatMap(({ was }) => Object.keys(was ?? {})));
    this.columns = [...new Set([...rows, ...dropped].flatMap(({ row }) => Object.keys(row)))];
    $("after-said").textContent = this.about(found, added, changed);
    $("after-old").textContent = this.isOld(found);
    $("after-compare").parentElement.hidden = !came;
    const head = this.columns.map((name) => make("th", { scope: "col", class: added.has(name) ? "new" : undefined }, name, added.has(name) ? make("small", {}, " new") : undefined));
    if (this.columns.length) $("after").tHead.replaceChildren(make("tr", {}, make("th", { scope: "col" }, "#"), ...head));

    // Those that were dropped are where they would have been.
    const left = [...dropped];
    const lines = [];
    const until = (from) => {
      while (left.length && left[0].number < from) lines.push(this.dropped(left.shift()));
    };
    rows.forEach((row, i) => {
      if (row.from !== undefined) until(row.from);
      lines.push(this.line(row, i));
    });
    until(Infinity);
    $("after").tBodies[0].replaceChildren(...lines);
    $("after").querySelector("td")?.setAttribute("tabindex", 0);
    $("after-box").scrollTo(scrollLeft, scrollTop);
  }

  /** Says what is not as the next run would have it. */
  isOld({ changed, error }) {
    const said = [];
    if (changed.length) said.push(`These rows are from before ${list(changed)} changed. Run the flow to get new ones.`);
    if (error) said.push(`There are no more, because of an error: ${error}`);
    return said.join(" ");
  }

  about({ isAgain, isPart, in: came, out, came: before, do: type, rows, dropped }, added, changed) {
    const all = rows.length < out ? ` The first ${rows.length.toLocaleString("en")} are here.` : "";
    if (!before && !isAgain) return `${count(out)}.${all}`;
    if (!before) return `${count(out)}.${all} Worked out from the ${isPart ? "first " : ""}rows of the last run.`;
    const parts = [`${count(came)} came in`];
    if (dropped.length) parts.push(`${dropped.length.toLocaleString("en")} ${dropped.length === 1 ? "was" : "were"} dropped`);
    parts.push(`${out.toLocaleString("en")} went on`);
    const said = [`${parts.join(", ")}.${all}`];
    if (added.size) said.push(`Added: ${list([...added])}.`);
    if (changed.size) said.push(`Changed: ${list([...changed])}.`);
    if (type === "group" && changed.size) said.push("Each is compared with the first row of its group.");
    if (isAgain) said.push(`Worked out from the ${isPart ? "first " : ""}rows of the last run.`);
    return said.join(" ");
  }

  line({ row, was = {}, new: added = [] }, i) {
    const cells = this.columns.map((name) => {
      if (!(name in row)) return make("td", { tabindex: -1 });
      const value = shorten(written(row[name]));
      const isChanged = Object.hasOwn(was, name);
      return make("td", { tabindex: -1, class: isChanged ? "changed" : added.includes(name) ? "new" : undefined }, ...(isChanged ? [make("del", {}, shorten(written(was[name]))), " ", make("ins", {}, value)] : [value]));
    });
    return make("tr", { "data-row": i }, make("th", { scope: "row" }, `${i + 1}`), ...cells);
  }

  dropped({ number, row }) {
    const cells = this.columns.map((name) => make("td", { tabindex: -1 }, name in row ? shorten(written(row[name])) : ""));
    return make("tr", { class: "dropped", "data-dropped": number }, make("th", { scope: "row" }, "dropped"), ...cells);
  }

  /** Shows where a value came from, and leads there. */
  async choose(cell) {
    const { row, dropped } = cell.parentElement.dataset;
    const field = this.columns[cell.cellIndex - 1];
    const { run, made, came } = this.found;
    // One that was dropped is still known as it came out of the stage before.
    const [stage, number] = row === undefined ? [came, dropped] : [this.stage, row];
    const chosen = (this.chosen = {});
    const said = await originOf(this.ask, { run, made, stage, row: Number(number), field }, this.openStep);
    if (this.chosen === chosen && cell.isConnected) $("after-origin").replaceChildren(`${field}: `, ...said);
  }
}

/** Rows are counted from 1 here, as in the tables. What comes after a colon is of the site. */
const countOne = (text) => {
  const [, place, rest] = text.match(/^([^:]*)(.*)$/s);
  return place.replace(/\brow (\d+)/g, (_, n) => `row ${Number(n) + 1}`) + rest;
};

/** Says where a value in the run of a flow came from. */
export async function originOf(ask, params, openStep) {
  try {
    const origins = await ask("flowOrigin", params);
    if (!origins.length) return ["no stage set it"];
    return [`from ${origins.map(({ text }) => countOne(text)).join(" and ")}`, ...stepsOf(origins, openStep)];
  } catch (error) {
    return [error.message];
  }
}
