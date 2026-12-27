// Choosing fields and inputs in the forms of a flow, rather than typing their names (EDT-21).

import { jsonInput, readJson } from "./form.js";
import { button, make } from "./make.js";
import { format, pathTo } from "./model.js";

/** A reference and nothing else. */
const whole = /^\$\{((?:row|input)\.[^${}]+|run\.(?:id|time))\}$/;

/** Which types of field a type can be made from. All take their own. */
const from = {
  string: ["url", "integer", "number", "boolean", "datetime"],
  url: ["string"],
  integer: ["number", "string"],
  number: ["integer", "string"],
  boolean: ["string"],
  datetime: ["string"],
};

const isNumber = ({ type }) => type === "integer" || type === "number";
const isPlain = ({ type }) => type !== "list" && type !== "object";
const only = (fields, fits) => Object.fromEntries(Object.entries(fields).filter(([, field]) => fits(field)));

/** Whether a value of this type can go where `wanted` is. */
export const fits = (wanted) => ({ type }) => !wanted || type === wanted || Boolean(from[wanted]?.includes(type));

const about = (type, seen) => `${type ? ` (${type})` : ""}${seen === undefined || seen === null ? "" : `: ${seen}`}`;

/** Options for fields, with their types and what they had in the last run. */
const optionsOf = (fields, seen = {}, value = (name) => name) =>
  Object.entries(fields).map(([name, { type }]) => make("option", { value: value(name) }, `${name}${about(type, seen[name])}`));

const group = (label, options) => (options.length ? [make("optgroup", { label }, ...options)] : []);

/**
 * What can be chosen in the form of a stage. `before` and `there` are the fields of the rows that come to it, and of
 * those of the other source or its bot; `seen` and `seenThere` are values that they had; `inputs` are those of the flow,
 * and `wanted` those of the bot.
 */
export class Choices {
  constructor(step, path, { before = {}, seen, there = {}, seenThere, inputs = {}, wanted }) {
    Object.assign(this, { step, path, before, seen, there, seenThere, inputs, wanted });
  }

  within(path) {
    return path.slice(this.path.length + 1);
  }

  /** The fields whose names can be at a place, or nothing if that takes something else. */
  names(path) {
    const at = this.within(path);
    const { do: type } = this.step;
    const all = { fields: this.before, seen: this.seen };
    const some = (fits) => ({ ...all, fields: only(this.before, fits) });
    if (/^(by|ignore)(\[\d+\])?$/.test(at) && ["unique", "sort", "group", "store"].includes(type)) return type === "store" || type === "group" ? all : some(isPlain);
    if (type === "split" && at === "field") return some(({ type }) => type === "list");
    if (type !== "group") return undefined;
    const works = at.match(/^fields[.[].+\.(sum|average|min|max|first|list)$/)?.[1];
    if (!works) return undefined;
    if (works === "sum" || works === "average") return some(isNumber);
    return works === "min" || works === "max" ? some(isPlain) : all;
  }

  /** The fields that names at a place have where they come from, and those that they have here if that is fixed. */
  pairs(path) {
    const at = this.within(path);
    const there = { fields: this.there, seen: this.seenThere };
    if (this.step.do === "join" && at === "by") return { there, here: { fields: this.before, seen: this.seen } };
    if (this.step.do === "join" && at === "fields") {
      const { by } = this.step;
      const keys = Array.isArray(by) ? by : Object.values(by ?? {});
      return { there: { ...there, fields: Object.fromEntries(Object.entries(this.there).filter(([name]) => !keys.includes(name))) } };
    }
    return this.step.do === "bot" && at === "fields" ? { there } : undefined;
  }

  /** What a value at a place can come from, or nothing if it is only a text. */
  sources(path) {
    const at = this.within(path);
    const { do: type } = this.step;
    const open = only(this.inputs, ({ secret }) => !secret);
    if (type === "limit" && at === "max") return { fields: {}, inputs: only(open, isNumber), kind: "a number" };
    if (type === "read" && at === "file") return { fields: {}, inputs: only(this.inputs, ({ type, default: usual }) => type === "file" && usual === undefined), kind: null };
    if (type === "bot" && at.startsWith("with")) {
      const name = Object.keys(this.wanted ?? {}).find((name) => pathTo(pathTo(this.path, "with"), name) === path);
      const { type: want, secret } = this.wanted?.[name] ?? {};
      return { fields: only(this.before, fits(want)), seen: this.seen, inputs: only(secret ? this.inputs : open, fits(want)), hasRun: fits(want)({ type: "string" }) };
    }
    // Not its id or note.
    if (!(type === "set" && at.startsWith("fields")) && !(type === "filter" && at.startsWith("when"))) return undefined;
    return { fields: this.before, seen: this.seen, inputs: open, hasRun: true, isText: /\bmatches\[0\]$/.test(at) };
  }
}

/** A list of fields to choose one of. One that is not there stays, so that it is seen what is wrong. */
function chooser(attributes, { fields, seen }, value, set, empty = "Choose a field") {
  const select = make("select", attributes, ...optionsOf(fields, seen));
  if (!value || !Object.hasOwn(fields, value)) select.prepend(make("option", { value: value || "" }, value ? `${value} (not there)` : empty));
  select.value = value || "";
  select.addEventListener("change", () => select.value !== (value || "") && set(select.value));
  return select;
}

/** Chooses the name of a field. */
export const nameOf = (at, value, names, name) => chooser({ id: `in:${at.path}`, "aria-label": name }, names, value, (given) => at.set(given));

/** Adds a field to a list. */
export function adder(text, { fields, seen }, taken, act) {
  const left = Object.fromEntries(Object.entries(fields).filter(([name]) => !taken.includes(name)));
  const select = make("select", { class: "known", "aria-label": text }, make("option", { value: "" }, "Add a field"), ...optionsOf(left, seen));
  select.disabled = !Object.keys(left).length;
  select.addEventListener("change", () => select.value && act(select.value));
  return select;
}

/** Pairs of fields: `all` has the name of each here, and there. */
export function pairOf(at, i, all, { here, there }, key, set) {
  const [name, other] = all[i];
  const give = (which) => (given) => {
    all[i][which] = given;
    set(true);
  };
  const isFree = (given) => {
    const isTaken = all.some(([taken], n) => n !== i && taken === given);
    if (isTaken) at.complain(`There is a ${given} already`);
    return !isTaken;
  };
  const from = chooser({ id: `in:${at.path} there`, "aria-label": here ? `Name of ${name} there` : `${key.name} ${i + 1}` }, there, other, (given) => {
    // It keeps the name it has there, unless it was given another.
    if (!here && name === other && isFree(given)) all[i][0] = given;
    give(1)(given);
  }, here ? "Choose the field there" : undefined);
  if (here) {
    const mine = chooser({ id: `in:${at.path}`, "aria-label": `${key.name} ${i + 1}` }, here, name, (given) => (isFree(given) ? give(0)(given) : at.changed(true)));
    return [mine, make("span", { class: "help" }, "is equal to"), from];
  }
  const called = make("input", { id: `in:${at.path}`, "aria-label": `Name of ${other} here`, placeholder: "the same name here", spellcheck: "false", autocomplete: "off" });
  called.value = called.applied = name === other ? "" : name;
  called.addEventListener("change", () => {
    const given = called.value.trim() || other;
    if (given === name) return;
    if (isFree(given)) give(0)(given);
    else at.changed(true);
  });
  return [from, make("span", { class: "help" }, "as"), called];
}

/** A value: a field, an input, a text that can have some of them in it, or JSON. `none` says what it is without one. */
export function valueOf(at, value, { fields, seen, inputs, hasRun, isText, kind: typed = "a text" }, { name, typedInput, none }) {
  const isWhole = typeof value === "string" && whole.test(value);
  // JSON that cannot be read yet is not in the value.
  const isJson = typed === "a text" && ((value !== undefined && typeof value !== "string") || at.unread.textAt(at.path) !== undefined);
  const now = isJson ? "json" : value === undefined ? "none" : isWhole ? value : "text";
  const isAlone = !isJson && (isWhole || now === "none" || typed === null);
  let input;
  /** Whether JSON is being typed for the first time, so that the value is still the one before. */
  let isNew = false;
  const groups = () => [
    ...group("Fields", optionsOf(fields, seen, (name) => `\${row.${name}}`)),
    ...group("Inputs", optionsOf(inputs, {}, (name) => `\${input.${name}}`)),
    ...group("This run", hasRun ? [make("option", { value: "${run.time}" }, "when it started"), make("option", { value: "${run.id}" }, "its id")] : []),
  ];
  const kind = make(
    "select",
    { id: isAlone ? `in:${at.path}` : undefined, class: "source", "aria-label": isAlone ? name : `Kind of ${name}` },
    none === undefined ? undefined : make("option", { value: "none" }, none),
    make("option", { value: "text" }, typed ?? "Choose an input"),
    typed === "a text" && !isText ? make("option", { value: "json" }, "JSON") : undefined,
    ...groups(),
  );
  if (isWhole && ![...kind.options].some((option) => option.value === value)) kind.append(make("option", { value }, `${value.slice(2, -1)} (not there)`));
  kind.value = now;
  kind.addEventListener("change", () => {
    const to = kind.value;
    if (to === now && !isNew) return;
    const text = input?.value ?? "";
    const json = readJson(text);
    if (to === "json") {
      if (json !== undefined && json !== null) return at.set(json, true);
      // The value stays as it is until there is JSON.
      isNew = true;
      input = jsonInput(isAlone ? "" : text, at, name);
      kind.removeAttribute("id");
      kind.parentElement.replaceChildren(kind, input);
      return input.focus();
    }
    at.unread.forget(at.path);
    if (to === "none") return at.set(undefined, true);
    if (to !== "text") return at.set(to, true);
    at.set(typed === "a number" ? 1 : typeof json === "string" ? json : text, true);
    at.focus(at.path);
  });
  if (isAlone) return make("div", { class: "item" }, kind);
  input = isJson ? jsonInput(value ?? "", at, name) : typedInput();
  if (isJson || typed !== "a text") return make("div", { class: "item" }, kind, input);
  // Where the caret was last.
  const more = make("select", { class: "known", "aria-label": `Put a field into ${name}` }, make("option", { value: "" }, "Put in"), ...groups());
  more.addEventListener("change", () => {
    if (!more.value) return;
    input.setRangeText(more.value, input.selectionStart, input.selectionEnd, "end");
    more.value = "";
    // A text that is only this is chosen from then on, and not typed.
    at.set(input.value, true);
  });
  return make("div", { class: "item" }, kind, input, more.options.length > 1 ? more : undefined);
}

/** The inputs of a bot, each with what it gets. `control` makes the control for one. */
export function inputsOf(value = {}, wanted, at, control) {
  const set = (name) => (given, anew) => {
    if (given === undefined) delete value[name];
    else value[name] = given;
    at.set(Object.keys(value).length ? value : undefined, anew);
  };
  const shown = Object.entries(wanted).map(([name, { type, required, default: usual, secret }]) => {
    const here = { ...at, path: pathTo(at.path, name), set: set(name) };
    const none = usual !== undefined ? `as the bot has it: ${JSON.stringify(usual)}` : required ? "Choose a value" : "nothing";
    return make(
      "div",
      { class: "entry", "data-path": here.path },
      make("div", {}, make("b", {}, name), make("span", { class: "help" }, ` ${type}${required && usual === undefined ? ", needed" : ""}${secret ? ", secret" : ""}`)),
      control(value[name], here, name, none),
    );
  });
  // Those that the bot does not have any more.
  const gone = Object.keys(value).filter((name) => !Object.hasOwn(wanted, name)).map((name) => {
    const path = pathTo(at.path, name);
    return make("div", { class: "entry", "data-path": path }, make("div", { class: "head" }, make("b", {}, name), button("✕", `Remove ${name}`, () => set(name)(undefined, true))));
  });
  if (!shown.length && !gone.length) return make("p", { class: "help" }, "The bot has no inputs.");
  return make("div", { class: "items" }, ...shown, ...gone);
}

/** Values for the inputs of a bot that have the name and the type of a field, or else of an input of the flow. */
export function givenBy(wanted, before, inputs) {
  const given = {};
  for (const [name, { type, secret }] of Object.entries(wanted ?? {})) {
    if (before[name]?.type === type) given[name] = `\${row.${name}}`;
    else if (inputs?.[name]?.type === type && (secret || !inputs[name].secret)) given[name] = `\${input.${name}}`;
  }
  return given;
}

/** What the words of the format mean in a form that is read, not written. */
const words = {
  Test: {
    equals: "Two values are equal", at_most: "The first is at most the second", at_least: "The first is at least the second",
    matches: "A text matches a pattern", all: "All of these hold", any: "At least one of these holds", not: "This does not hold", js: "A script says so",
  },
  Summary: { count: "how many rows", sum: "the sum of", min: "the smallest", max: "the largest", average: "the average of", first: "the first", list: "all, as a list" },
};

/** The variants of something with a word for each, and what is rarely needed at the end. */
export function variantsOf(name) {
  const { variants } = format.named[name];
  const said = words[name];
  if (!said) return variants;
  const all = variants.map((variant) => ({ ...variant, label: said[variant.name] ?? variant.name }));
  return [...all.filter(({ name }) => name !== "js"), ...all.filter(({ name }) => name === "js")];
}
