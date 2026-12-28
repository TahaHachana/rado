// Forms, made from the format's description (EDT-3). Each control changes the draft in place.

import { adder, nameOf, pairOf, valueOf, variantsOf } from "./fields.js";
import { button, make } from "./make.js";
import { blank, blankVariant, clone, format, isFlow, pathTo, renameKey, stepKeys } from "./model.js";

/**
 * Where a control is and what it changes. `set` takes the new value, or nothing to leave the key out. `now` is told
 * after each change, and with true when the form must be made anew. `unread` has what was typed and cannot be read.
 */
const inside = (at, key, set) => ({ ...at, path: pathTo(at.path, key), set });

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

/** Keys that need not be given, but that people often want. */
const usual = {
  click: [], download: ["at", "url", "name", "to"], screenshot: ["at", "full", "name", "to"], pdf: ["name", "to"], cookies: ["url", "to"], remove: ["optional"], style: ["optional"], press: ["at"], set: ["fields", "vars"], js: ["at", "to"], each: ["max", "into"], paginate: ["max"], while: ["max"], each_option: ["max", "into"], load_more: ["max"],
  scroll: ["at", "until"], wait: ["for", "ms"], fail: ["message"], stop: ["message"],
  bot: ["with", "fields", "parallel"], split: ["to"], group: ["by"], join: ["fields", "only"], store: ["only", "to"], SetField: ["clean", "type"],
  Read: ["at", "get", "until", "optional"], Settings: ["timeout", "navigationTimeout", "delay"], Field: ["items", "fields"], Input: ["items", "fields", "default"],
};

/** Where "More" was opened, by the step and the path in it. */
const opened = new Set();

/** The form of an object: one field per key. What is neither needed nor set nor usual is folded away (EDT-15). */
export function object(def, value, at) {
  const keys = def.keys.filter((key) => applies(def, key, value));
  // In a flow, a script is for what cannot be chosen (EDT-21).
  const isScript = ({ name }) => isFlow() && name === "js" && value.js === undefined;
  const isShown = (key) => !isScript(key) && isUsual(key);
  const isUsual = ({ name, required }) => def.name === "Bot" || required || value[name] !== undefined || def.oneOf?.includes(name) || usual[def.name]?.includes(name);
  const rest = keys.filter((key) => !isShown(key));
  // One alone takes no more room than what would hide it.
  if (rest.length < 2 && !rest.some(isScript)) return fields(def, keys, value, at);
  const more = make(
    "details",
    { class: "more", open: opened.has(at.within(at.path)) },
    make("summary", {}, "More ", make("span", { class: "help" }, rest.map((key) => key.name).join(", "))),
    ...fields(def, rest, value, at),
  );
  more.addEventListener("toggle", () => (more.open ? opened.add(at.within(at.path)) : opened.delete(at.within(at.path))));
  return [...fields(def, keys.filter(isShown), value, at), more];
}

function fields(def, keys, value, at) {
  return keys.map((key) => {
    const here = inside(at, key.name, (given, anew) => {
      if (given === undefined || (!key.required && same(given, key.default))) delete value[key.name];
      else value[key.name] = given;
      if (key.name === "type" && def.keys.some((other) => other.name === "items")) {
        fitType(value);
        anew = true;
      }
      at.changed(anew);
    });
    return field(key, value[key.name], here);
  });
}

/** Whether to show a key. What only some types of field have would be in the way of the others. */
function applies(def, key, value) {
  if (def.name === "Read" && key.name === "until") return value.until !== undefined || value.get === "range";
  if (!["Field", "Input", "SetField"].includes(def.name)) return true;
  if (key.name !== "items" && key.name !== "fields") return true;
  return value[key.name] !== undefined || value.type === { items: "list", fields: "object" }[key.name];
}

/** Lists have `items`, objects have `fields`, and others neither. */
function fitType(value) {
  if (value.type !== "list") delete value.items;
  else value.items ??= { type: "string" };
  if (value.type !== "object") delete value.fields;
}

const composite = new Set(["json", "data", "tagged", "object"]);

function field(key, value, at) {
  const { shape } = key;
  const help = [key.help, shape.hint ?? shape.of?.hint].filter(Boolean).join(" ");
  const isMissing = value === undefined && !key.required;
  let body = at.own?.(at, value);
  if (body) {
    // The page has a control of its own for it.
  } else if (isMissing && composite.has(shape.is) && key.default == null) {
    body = add(`Add ${key.name}`, at, () => at.set(blank(shape), true));
  } else if (composite.has(shape.is) || ["list", "map", "pair", "selector", "files", "either"].includes(shape.is)) {
    body = control(shape, value ?? clone(key.default) ?? blank(shape), at, key);
    if (!key.required && key.default == null && composite.has(shape.is)) {
      body = make("div", {}, body, button("Remove", `Remove ${key.name}`, () => at.set(undefined, true)));
    }
  } else {
    body = control(shape, value, at, key);
  }
  const input = body.matches?.("input, select, textarea") ? body : undefined;
  if (input) input.setAttribute("aria-describedby", `help:${at.path}`);
  return make(
    "div",
    { class: `field ${shape.is}`, "data-path": at.path, role: input ? undefined : "group", "aria-label": input ? undefined : key.name },
    input ? make("label", { for: input.id }, key.name) : make("span", { class: "label" }, key.name),
    body,
    make("p", { class: "help", id: `help:${at.path}` }, help),
  );
}

/** A button that adds something, whose first control then gets the focus. */
const add = (text, at, act) => button(text, text, () => {
  act();
  at.focus(at.path);
});

/** What can be typed for a value. `key` says what it is when left out. */
function typed(at, value, key, read, { rows = 1, mode, name, isLine = mode === "numeric" } = {}) {
  // A text can be long, and wraps.
  const input = make(isLine ? "input" : "textarea", {
    id: `in:${at.path}`,
    rows: isLine ? undefined : rows,
    autocomplete: isLine ? "off" : undefined,
    class: rows > 1 ? "code" : undefined,
    spellcheck: "false",
    inputmode: mode,
    "aria-label": name,
    placeholder: key?.required === false ? (key.default == null ? "not set" : `${key.default}`) : undefined,
  });
  input.value = value ?? "";
  // What was typed since is not applied yet.
  input.applied = input.value;
  // Each value is applied once, when the field is left or with Enter.
  const apply = () => {
    input.applied = input.value;
    // A key that is there without a text stays as it is until somebody changes it.
    if (input.value === "" && value === "") return;
    let given;
    if (input.value !== "" || key?.required !== false) {
      try {
        given = read(input.value);
      } catch ({ message }) {
        return at.unread.keep(at.path, input.value, message);
      }
    }
    at.unread.forget(at.path);
    at.set(given);
  };
  input.addEventListener("change", apply);
  input.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" || event.shiftKey || (rows > 1 && !event.ctrlKey)) return;
    event.preventDefault();
    apply();
  });
  return input;
}

const whole = (text) => (/^\d{1,15}$/.test(text.trim()) ? Number(text) : text);

function choice(at, words, value, act, name) {
  const options = words.map((word) => make("option", { value: word.name, title: word.help }, word.label ?? word.name));
  const select = make("select", { id: `in:${at.path}`, "aria-label": name }, ...options);
  select.value = value ?? "";
  select.addEventListener("change", () => act(select.value));
  return select;
}

function control(shape, value, at, key) {
  const name = key?.name;
  switch (shape.is) {
    case "text": {
      const [names, sources] = [at.choices?.names(at.path), at.choices?.sources(at.path)];
      const typedInput = () => typed(at, value, key, (text) => text, { name });
      if (names) return nameOf(at, value, names, name);
      return sources ? valueOf(at, value, sources, { name, typedInput }) : typedInput();
    }
    case "code": return typed(at, value, key, (text) => text, { name, rows: 4 });
    case "integer": return typed(at, value, key, whole, { name, mode: "numeric" });
    case "boolean": {
      const input = make("input", { type: "checkbox", id: `in:${at.path}`, "aria-label": name });
      input.checked = value ?? key?.default ?? false;
      input.addEventListener("change", () => at.set(input.checked));
      return input;
    }
    case "templated": {
      const sources = at.choices?.sources(at.path);
      if (sources) return valueOf(at, value, sources, { name, typedInput: () => control(shape.of, value, at, key) });
      if (shape.of.is !== "boolean") return control(shape.of, value, at, key);
      if (typeof value === "string") return typed(at, value, undefined, (text) => ({ true: true, false: false })[text] ?? text, { name });
      const words = [
        { name: "true", help: "" },
        { name: "false", help: "" },
        { name: "reference", label: "from a reference", help: "Such as ${input.name}" },
      ];
      return choice(at, words, String(value ?? key?.default ?? false), (word) => {
        if (word === "reference") at.set("${input.name}", true);
        else at.set(word === "true");
      }, name);
    }
    case "words": {
      const words = key?.required === false && key.default == null ? [{ name: "", label: "not set" }, ...shape.words] : shape.words;
      return choice(at, words, value ?? key?.default, (word) => at.set(word || undefined), name);
    }
    case "selector": return several(value, at, key, selectors);
    case "files": return several(value, at, key, files);
    case "list": return list(shape, value, at, key);
    case "pair":
      return make("div", { class: "items" }, ...shape.of.map((of, i) => {
        const here = inside(at, i, (given, anew) => {
          value[i] = given;
          at.set(value, anew);
        });
        // Only "replace" has two of them.
        const label = make("span", { class: "help" }, i ? "Put this there" : "Find this");
        return make("div", { class: "item", "data-path": here.path }, label, control(of, value[i], here, { name: `${name} ${i + 1}` }));
      }));
    case "map": return map(shape, value, at, key);
    case "object": {
      const here = { ...at, changed: (anew) => at.set(value, anew) };
      return make("div", { class: "object" }, ...object(format.named[shape.name], value, here));
    }
    case "tagged": return tagged(shape, value, at, name);
    case "either": return either(shape, value, at, key);
    case "data":
    case "json": return data(value, at, name);
    default: return make("span", {}, JSON.stringify(value));
  }
}

/** What can be written in two ways, of which the shorter is for the usual case. */
function either({ of: [short, long] }, value, at, key) {
  if (short.is === "object") {
    // A value, or how to work it out.
    const isWhole = typeof value === "object" && value !== null && !Array.isArray(value);
    const whole = isWhole ? value : { value };
    const set = (anew) => {
      const [only, ...more] = Object.keys(whole);
      const isPlain = only === "value" && !more.length && (typeof whole.value !== "object" || whole.value === null || Array.isArray(whole.value));
      at.set(isPlain ? whole.value : whole, anew);
    };
    return make("div", { class: "object" }, ...object(format.named[short.name], whole, { ...at, changed: set }));
  }
  if (short.is === "text") {
    // A field, and which way to sort by it.
    let [name, way] = typeof value === "string" ? [value] : Object.entries(value)[0];
    const [usual, ...others] = long.of.words;
    way ??= usual.name;
    const set = () => at.set(others.some((other) => other.name === way) ? { [name]: way } : name);
    const here = { ...at, set: (given) => ((name = given), set()) };
    const names = at.choices?.names(at.path);
    const input = names ? nameOf(here, name, names, key?.name) : typed(here, name, undefined, (text) => text, { name: key?.name });
    const words = long.of.words.map((word) => ({ ...word, label: word.help.replace(/\.$/, "") }));
    return make("div", { class: "item" }, input, choice({ ...at, path: `${at.path} way` }, words, way, (to) => ((way = to), set()), `Order of ${key?.name}`));
  }
  return pairs(value, at, key);
}

/** Names of fields, some of which have another name where they come from. */
function pairs(value, at, key) {
  const all = Array.isArray(value) ? value.map((name) => [name, name]) : Object.entries(value);
  const set = (anew) => {
    if (!all.length && key?.required === false) at.set(undefined, anew);
    else at.set(all.every(([name, there]) => name === there) ? all.map(([name]) => name) : Object.fromEntries(all), anew);
  };
  const known = at.choices?.pairs(at.path);
  if (known) {
    const items = all.map(([name], i) => {
      const here = inside(at, Array.isArray(value) ? i : name, undefined);
      const remove = button("✕", `Remove ${name}`, () => (all.splice(i, 1), set(true)));
      return make("div", { class: "item", "data-path": here.path }, ...pairOf(here, i, all, known, key, set), remove);
    });
    const taken = all.map((pair) => pair[known.here ? 0 : 1]);
    return make("div", { class: "items" }, ...items, adder(`Add to ${key.name}`, known.here ?? known.there, taken, (name) => {
      // What has the same name there is likely the same.
      all.push([name, !known.here || Object.hasOwn(known.there.fields, name) ? name : ""]);
      set(true);
    }));
  }
  const shown = all.map(([name, there], i) => {
    const here = inside(at, Array.isArray(value) ? i : name, (given) => {
      if (all.some(([other], n) => n !== i && other === given)) {
        at.complain(`There is a ${given} already`);
        return at.changed(true);
      }
      all[i] = [given, there === name ? given : there];
      set(true);
    });
    const from = { ...here, path: `${here.path} there`, set: (given) => ((all[i][1] = given || name), set(true)) };
    const other = typed(from, there === name ? "" : there, undefined, (text) => text, { name: `Name of ${name} there` });
    other.placeholder = "the same name there";
    const remove = button("✕", `Remove ${name}`, () => (all.splice(i, 1), set(true)));
    return make("div", { class: "item", "data-path": here.path }, typed(here, name, undefined, (text) => text, { name: `${key?.name} ${i + 1}` }), other, remove);
  });
  const text = `Add to ${key?.name}`;
  const more = button(text, text, () => {
    if (all.some(([name]) => name === "")) return;
    all.push(["", ""]);
    set(true);
    at.focus(pathTo(at.path, all.every(([name, there]) => name === there) ? all.length - 1 : ""));
  });
  return make("div", { class: "items" }, ...shown, more);
}

const selectors = {
  other: "fallback", remove: "Remove this selector", add: "Add a fallback", help: "Add a selector to try when the ones before match nothing",
};
const files = { other: "file", remove: "Remove this file", add: "Add a file", help: "Add a file, such as ${input.photo}" };

/** A text, or a list of them. */
function several(value, at, key, words) {
  const all = [value].flat();
  const set = (anew) => {
    if (all.length === 1 && all[0] === "" && !key?.required) at.set(undefined, anew);
    else at.set(all.length === 1 ? all[0] : [...all], anew);
  };
  const inputs = all.map((one, i) => {
    const here = all.length === 1 ? at : inside(at, i);
    const input = typed({ ...here, set: (given) => ((all[i] = given), set()) }, one, undefined, (text) => text, {
      name: i ? `${key?.name}, ${words.other} ${i + (words === files)}` : key?.name,
    });
    // What it matches is shown as it is typed.
    if (words === selectors) input.dataset.selector = "";
    if (!one && !key?.required) input.placeholder = "not set";
    return make(
      "div",
      { class: "item", "data-path": all.length === 1 ? undefined : here.path },
      input,
      all.length > 1 ? button("✕", words.remove, () => (all.splice(i, 1), set(true))) : undefined,
    );
  });
  const more = button(words.add, words.help, () => {
    all.push("");
    set(true);
    at.focus(pathTo(at.path, all.length - 1));
  });
  return make("div", { class: "items" }, ...inputs, all[0] ? more : undefined);
}

/** Buttons to move or remove the item `i` of `count`. */
function order(what, i, count, move, remove) {
  const up = button("↑", `Move ${what} up`, () => move(i, i - 1));
  const down = button("↓", `Move ${what} down`, () => move(i, i + 1));
  up.disabled = i === 0;
  down.disabled = i === count - 1;
  return make("span", { class: "order" }, up, down, button("✕", `Remove ${what}`, () => remove(i)));
}

function list(shape, value, at, key) {
  const name = key?.name ?? "";
  const items = [...value];
  const move = (from, to) => {
    items.splice(to, 0, ...items.splice(from, 1));
    at.set(items, true);
  };
  const remove = (i) => (items.splice(i, 1), at.set(items, true));
  const ofSteps = shape.of.is === "list";
  const shown = ofSteps ? [] : items.map((item, i) => {
    const here = inside(at, i, (given, anew) => {
      items[i] = given;
      at.set(items, anew);
    });
    const what = `${name} ${i + 1}`;
    return make("div", { class: "item", "data-path": here.path }, control(shape.of, item, here, { name: what }), order(what, i, items.length, move, remove));
  });
  const names = at.choices?.names(at.path);
  if (names) {
    const taken = items.map((item) => (typeof item === "string" ? item : Object.keys(item)[0]));
    return make("div", { class: "items" }, ...shown, adder(`Add to ${name}`, names, taken, (name) => (items.push(name), at.set(items, true))));
  }
  const text = ofSteps ? (isFlow() ? "Add a source" : "Add an alternative") : `Add to ${name}`;
  // One of a few words is there once at most.
  const left = shape.of.is === "words" ? shape.of.words.filter((word) => !items.includes(word.name)) : undefined;
  if (left?.length === 0) return make("div", { class: "items" }, ...shown);
  const more = button(text, text, () => {
    items.push(left ? left[0].name : blank(shape.of));
    at.set(items, true);
    at.focus(pathTo(at.path, items.length - 1));
  });
  return make("div", { class: "items" }, ...shown, more);
}

function map(shape, value, at, key) {
  const names = Object.keys(value);
  // The fields of the output that are not here yet.
  const others = at.known?.(at.path)?.filter((name) => !names.includes(name));
  const rebuild = (order) => at.set(Object.fromEntries(order.map((name) => [name, value[name]])), true);
  const shown = names.map((name, i) => {
    const here = inside(at, name, (given, anew) => {
      value[name] = given;
      at.set(value, anew);
    });
    const input = make("input", { class: "name", id: `name:${here.path}`, "aria-label": `Name of ${name}`, spellcheck: "false", autocomplete: "off" });
    input.value = input.applied = name;
    if (others?.length) input.setAttribute("list", `known:${at.path}`);
    input.addEventListener("change", () => {
      const to = input.value.trim();
      if (to === name) return;
      if (!to || names.includes(to)) {
        input.value = name;
        return at.complain(to ? `There is a ${to} already` : "A name cannot be empty");
      }
      renameKey(value, name, to);
      at.renamed?.(here.path, name, to);
      at.set(value, true);
      at.focus(pathTo(at.path, to), "name:");
    });
    const move = (from, to) => {
      const order = [...names];
      order.splice(to, 0, ...order.splice(from, 1));
      rebuild(order);
    };
    return make(
      "div",
      { class: "entry", "data-path": here.path },
      make("div", { class: "head" }, input, order(name, i, names.length, move, () => rebuild(names.filter((other) => other !== name)))),
      at.filledBy?.(here.path, name),
      control(shape.of, value[name], here, { name }),
    );
  });
  const text = `Add to ${key?.name ?? "it"}`;
  const more = button(text, text, () => {
    let name = "new";
    for (let n = 2; names.includes(name); n++) name = `new${n}`;
    value[name] = blank(shape.of);
    at.set(value, true);
    at.focus(pathTo(at.path, name), "name:");
  });
  if (!others?.length) return make("div", { class: "items" }, ...shown, more);
  const options = [make("option", { value: "" }, at.known.text ?? "Fill one of the output"), ...others.map((name) => make("option", { value: name }, name))];
  const known = make("select", { class: "known", "aria-label": at.known.text ?? "Fill a field of the output" }, ...options);
  known.addEventListener("change", () => {
    const name = known.value;
    if (!name) return;
    value[name] = at.known.value?.(at.path, name) ?? blank(shape.of);
    at.set(value, true);
    at.focus(pathTo(at.path, name));
  });
  const list = make("datalist", { id: `known:${at.path}` }, ...others.map((name) => make("option", { value: name })));
  return make("div", { class: "items" }, ...shown, make("div", { class: "line" }, more, known), list);
}

function tagged(shape, value, at, name) {
  const variants = isFlow() ? variantsOf(shape.name) : format.named[shape.name].variants;
  const word = typeof value === "string" ? value : Object.keys(value)[0];
  const variant = variants.find((variant) => variant.name === word);
  const select = choice(at, variants, word, (to) => {
    const next = blankVariant(variants.find((variant) => variant.name === to));
    const inner = variant?.shape && next[to] !== undefined;
    if (inner && same(variant.shape, variants.find((variant) => variant.name === to).shape)) next[to] = value[word];
    at.set(next, true);
  }, name);
  const here = inside(at, word, (given, anew) => {
    value[word] = given;
    at.set(value, anew);
  });
  const inner = variant?.shape && make("div", { "data-path": here.path }, control(variant.shape, value[word], here, { name: word, required: true }));
  return make("div", { class: "tagged" }, select, inner, make("p", { class: "help" }, variant?.help ?? ""));
}

/** Any JSON. Most of the time it is text, so that needs no quotes. */
function data(value, at, name) {
  const sources = at.choices?.sources(at.path);
  if (sources) return valueOf(at, value, sources, { name, typedInput: () => dataInput(value, at, name) });
  // Whoever types JSON for the first time may not be done.
  const isText = typeof value === "string" && at.unread.textAt(at.path) === undefined;
  let input = isText ? dataInput(value, at, name) : jsonInput(value, at, name);
  const kind = make(
    "select",
    { "aria-label": `Kind of ${name}` },
    make("option", { value: "text" }, "text"),
    make("option", { value: "json" }, "JSON"),
  );
  kind.value = isText ? "text" : "json";
  kind.addEventListener("change", () => {
    // What is typed there now, which `value` may be older than.
    const text = input.value;
    const json = readJson(text);
    if (kind.value === "text") {
      at.unread.forget(at.path);
      return at.set(typeof json === "string" ? json : text, true);
    }
    if (json !== undefined && json !== null) return at.set(json, true);
    // It stays a text until there is JSON.
    const typed = jsonInput(text, at, name);
    input.replaceWith(typed);
    input = typed;
    input.focus();
  });
  return make("div", { class: "item" }, input, kind);
}

/** What a text is as JSON, or nothing if it is none. */
export function readJson(text) {
  try {
    return JSON.parse(text);
  } catch {
    return undefined;
  }
}

/** What JSON is typed in. What cannot be read stays there, and is not applied. */
export function jsonInput(value, at, name) {
  const input = typed(at, value === "" ? "" : JSON.stringify(value), undefined, (text) => {
    const json = readJson(text);
    if (json === undefined) throw new Error("This is not valid JSON, so it was not applied");
    return json;
  }, { name });
  const text = at.unread.textAt(at.path);
  if (text !== undefined) input.value = input.applied = text;
  return input;
}

export function dataInput(value, at, name) {
  if (typeof value === "string") return typed(at, value, undefined, (text) => text, { name });
  return jsonInput(value, at, name);
}

/** The title of a step's form, with its id to be renamed there. */
export function stepTitle(step, at, ...title) {
  const [key] = format.common;
  const here = inside(at, key.name, (id) => {
    step[key.name] = id;
    at.changed();
  });
  const input = typed(here, step[key.name], key, (text) => text, { isLine: true });
  // How it is written is said when it is wrong.
  input.title = key.help;
  return make("div", { class: "field title", "data-path": here.path }, make("h2", {}, ...title), make("label", { for: input.id }, key.name), input);
}

/** The form of a step, under its title. */
export function stepForm(step, def, at) {
  const [, ...common] = format.common;
  const alternatives = stepKeys(def).filter((key) => key.shape.of.is === "list");
  const own = def.keys.filter((key) => !stepKeys(def).includes(key) || alternatives.includes(key));
  const form = object({ ...def, keys: [...own, ...common] }, step, at);
  if (def.oneOf.length) form.unshift(make("p", { class: "help" }, `Give one of ${def.oneOf.join(" and ")}.`));
  return form;
}
