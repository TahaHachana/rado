// The bot as JSON, and what can be done to it.

/** Describes the format; see format.rs. */
export let format;
export function setFormat(described) {
  format = described;
}

export const clone = (json) => structuredClone(json);

/** The path of a key or list item as rado writes it in problems. */
export function pathTo(path, key) {
  if (typeof key === "number") return `${path}[${key}]`;
  if (!/^[\p{L}\p{N}_-]+$/u.test(key)) return `${path}[${JSON.stringify(key)}]`;
  return path ? `${path}.${key}` : key;
}

/** Whether `path` is `outer` or in it. */
export const isIn = (path, outer) => path === outer || (path.startsWith(outer) && /[.[]/.test(path[outer.length]));

export const definition = (step) => format.steps.find((def) => def.name === step.do);

const holdsSteps = (shape) => shape.is === "step" || (shape.is === "list" && holdsSteps(shape.of));

/** The keys of a step that are edited in the list of steps, not in its form. */
export const stepKeys = (def) => def.keys.filter((key) => holdsSteps(key.shape));

/** The lists of steps that a step holds: the keys and indices to each, and a word for people. */
export function listsOf(step) {
  return stepKeys(definition(step) ?? { keys: [] }).flatMap((key, i) => {
    if (key.shape.of.is === "step") return [{ keys: [key.name], word: i > 0 ? key.name : "" }];
    return (step[key.name] ?? []).map((_, n) => ({ keys: [key.name, n], word: n > 0 ? "or" : "first" }));
  });
}

/** A list of steps, which is made when it is missing and `make` is given. */
export function listAt(bot, keys, make = false) {
  let json = bot;
  for (const key of keys) {
    if (json[key] === undefined && make) json[key] = [];
    json = json?.[key];
  }
  return json ?? [];
}

/**
 * The steps in the order they are shown. A list without steps has one row, without a step, so that there is a place to
 * add the first.
 */
export function rows(bot, keys = ["steps"], depth = 0, word = "", holder = undefined) {
  const path = keys.reduce(pathTo, "");
  const steps = listAt(bot, keys);
  if (!steps.length) return [{ keys, index: 0, depth, word, holder, path, key: path }];
  return steps.flatMap((step, index) => {
    const row = {
      step, keys, index, depth, holder,
      word: index === 0 ? word : "",
      path: pathTo(path, index),
      key: step.id,
    };
    const inner = listsOf(step).flatMap((list) => rows(bot, [...keys, index, ...list.keys], depth + 1, list.word, row));
    row.holds = inner.length > 0;
    return [row, ...inner];
  });
}

export function allSteps(steps) {
  return steps.flatMap((step) => [step, ...listsOf(step).flatMap((list) => allSteps(listAt(step, list.keys)))]);
}

/** An id that no step has, made from another or from a step type. */
function freshId(base, taken) {
  base = base.replace(/-\d+$/, "");
  let id = base;
  for (let n = 2; taken.has(id); n++) id = `${base}-${n}`;
  taken.add(id);
  return id;
}

const idsOf = (bot) => new Set(allSteps(bot.steps).map((step) => step.id));

/** A value to start from, as empty as the format allows. */
export function blank(shape) {
  switch (shape.is) {
    case "integer": return shape.min;
    case "boolean": return false;
    case "templated": return blank(shape.of);
    case "words": return shape.words[0].name;
    case "list": return [];
    case "pair": return shape.of.map(blank);
    case "map": return {};
    case "object": return blankObject(format.named[shape.name]);
    case "tagged": return blankVariant(format.named[shape.name].variants[0]);
    default: return "";
  }
}

export const blankVariant = (variant) => (variant.shape ? { [variant.name]: blank(variant.shape) } : variant.name);

function blankObject(def) {
  // Of several keys of which one is needed, the first is the usual one.
  const needed = def.keys.filter((key) => key.required || key.name === def.oneOf[0]);
  return Object.fromEntries(needed.map((key) => [key.name, blank(key.shape)]));
}

export function newStep(bot, type) {
  const def = format.steps.find((def) => def.name === type);
  const step = { id: freshId(type, idsOf(bot)), do: type, ...blankObject(def) };
  for (const key of stepKeys(def)) if (key.required && key.shape.of.is === "list") step[key.name] = [[], []];
  return step;
}

// Changes to the list of steps. Each returns the id of the step to select then, or a row's key.

export function insert(bot, row, step) {
  listAt(bot, row.keys, true).splice(row.step ? row.index + 1 : 0, 0, step);
  return step.id;
}

/** Adds a step before or after another, and gives it and those in it ids. */
export function insertAt(bot, row, step, isAfter) {
  const taken = idsOf(bot);
  const named = ({ do: type, ...rest }) => ({ id: freshId(type, taken), do: type, ...rest, ...(rest.steps && { steps: rest.steps.map(named) }) });
  const added = named(step);
  listAt(bot, row.keys, true).splice(row.step ? row.index + (isAfter ? 1 : 0) : 0, 0, added);
  return added.id;
}

/** The step just before a place in the bot. */
export const stepBefore = (bot, row, isAfter) => listAt(bot, row.keys)?.[row.index - (isAfter ? 0 : 1)];

/** Reads steps that were copied: one, or a list. Nothing if the text is something else. */
export function stepsIn(text) {
  let json;
  try {
    json = JSON.parse(text);
  } catch {
    return undefined;
  }
  const steps = [json].flat();
  const isStep = (step) => typeof step === "object" && step !== null && definition(step) !== undefined
    && listsOf(step).every(({ keys }) => {
      const list = keys.reduce((of, key) => of?.[key], step);
      return list === undefined || (Array.isArray(list) && list.every(isStep));
    });
  return steps.length && steps.every(isStep) ? steps : undefined;
}

/** Adds copied steps after a row. Ids that the bot has already are made anew. */
export function paste(bot, row, steps) {
  const taken = idsOf(bot);
  const added = clone(steps);
  for (const step of allSteps(added)) {
    if (typeof step.id !== "string" || taken.has(step.id)) step.id = freshId(step.id || step.do, taken);
    else taken.add(step.id);
  }
  listAt(bot, row.keys, true).splice(row.step ? row.index + 1 : 0, 0, ...added);
  return added.at(-1).id;
}

/** Puts a copy of a step after it. */
export function duplicate(bot, row) {
  const taken = idsOf(bot);
  const step = clone(row.step);
  for (const inner of allSteps([step])) inner.id = freshId(inner.id, taken);
  return insert(bot, row, step);
}

export function remove(bot, row) {
  const steps = listAt(bot, row.keys);
  if (!row.step) {
    // Of alternatives, an empty one can go.
    const [n] = row.keys.slice(-1);
    if (typeof n !== "number") return row.key;
    listAt(bot, row.keys.slice(0, -1)).splice(n, 1);
    return row.holder.key;
  }
  steps.splice(row.index, 1);
  return (steps[row.index] ?? steps[row.index - 1])?.id ?? row.keys.reduce(pathTo, "");
}

/** Moves a step up or down: in its list, or to the list before or after that in the same step. */
export function move(bot, row, by) {
  const steps = listAt(bot, row.keys);
  if (!row.step) return row.key;
  let [to, index] = [steps, row.index + by];
  if (index < 0 || index >= steps.length) {
    if (!row.holder) return row.key;
    const lists = listsOf(row.holder.step);
    const inner = row.keys.slice(row.holder.keys.length + 1);
    const next = lists[lists.findIndex((list) => String(list.keys) === String(inner)) + by];
    if (!next) return row.key;
    to = listAt(row.holder.step, next.keys, true);
    index = by > 0 ? 0 : to.length;
  }
  steps.splice(row.index, 1);
  to.splice(index, 0, row.step);
  return row.key;
}

/** Moves a step into the one before it. */
export function moveIn(bot, row) {
  const before = row.step && listAt(bot, row.keys)[row.index - 1];
  const list = before && listsOf(before)[0];
  if (!list) return row.key;
  listAt(bot, row.keys).splice(row.index, 1);
  listAt(before, list.keys, true).push(row.step);
  return row.key;
}

/** Moves a step out of the one that holds it, to after that. */
export function moveOut(bot, row) {
  if (!row.step || !row.holder) return row.key;
  listAt(bot, row.keys).splice(row.index, 1);
  listAt(bot, row.holder.keys).splice(row.holder.index + 1, 0, row.step);
  return row.key;
}

/** Moves a step before or after another, or into the list without steps that `to` stands for. */
export function moveTo(bot, row, to, isAfter) {
  const inside = [...row.keys, row.index];
  // Not into itself.
  if (inside.every((key, i) => to.keys[i] === key)) return row.key;
  const list = listAt(bot, to.keys, true);
  const next = to.step && list[to.index + (isAfter ? 1 : 0)];
  if (next === row.step) return row.key;
  listAt(bot, row.keys).splice(row.index, 1);
  list.splice(next ? list.indexOf(next) : list.length, 0, row.step);
  return row.key;
}

// Renaming.

/** `object` with another name for a key, in the same place. */
export function renameKey(object, from, to) {
  const entries = Object.entries(object).map(([key, value]) => [key === from ? to : key, value]);
  for (const key of Object.keys(object)) delete object[key];
  Object.assign(object, Object.fromEntries(entries));
}

const escaped = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** Changes references such as `${row.from}` in text, and `row.from` in JavaScript. */
function renameReferences(json, kind, from, to) {
  const inText = new RegExp(`(?<!\\$)\\$\\{${kind}\\.${escaped(from)}\\}`, "g");
  const inCode = new RegExp(`(?<![\\w$.])${kind}\\.${escaped(from)}(?![\\w$])`, "g");
  const visit = (value, key) => {
    if (typeof value === "string") {
      if (key !== "js" && key !== "code") return value.replace(inText, () => `\${${kind}.${to}}`);
      return /^[\w$]+$/.test(to) ? value.replace(inCode, () => `${kind}.${to}`) : value;
    }
    if (value && typeof value === "object") for (const inner of Object.keys(value)) value[inner] = visit(value[inner], inner);
    return value;
  };
  visit(json);
}

/** Changes what refers to an input. */
export function renameInput(bot, from, to) {
  renameReferences(bot.steps, "input", from, to);
  renameReferences(bot.settings, "input", from, to);
}

/**
 * Changes what fills or reads an output field. `lists` are the list fields that it is in, since the row in a loop with
 * `into` is an item of its list.
 */
export function renameField(bot, lists, from, to) {
  const visit = (steps, scope) => {
    for (const step of steps) {
      const inner = step.into === undefined ? scope : [...scope, step.into];
      const nested = listsOf(step);
      for (const list of nested) visit(listAt(step, list.keys), inner);
      if (String(scope) !== String(lists)) continue;
      const own = Object.entries(step).filter(([key]) => !nested.some((list) => list.keys[0] === key));
      for (const [key, value] of own) {
        const box = { [key]: value };
        renameReferences(box, "row", from, to);
        step[key] = box[key];
      }
      if ((step.do === "extract" || step.do === "set") && step.fields && from in step.fields) renameKey(step.fields, from, to);
      if (step.to === `row.${from}`) step.to = `row.${to}`;
      if (step.into === from) step.into = to;
    }
  };
  visit(bot.steps, []);
}

// Fields that steps fill, and those of the output.

/** What fills fields of the row: `{ lists, name, id, def, isInto }`, where `lists` is as for `renameField`. */
export function fills(bot) {
  const found = [];
  const visit = (steps, lists) => {
    for (const step of steps) {
      const { id } = step;
      if (step.do === "extract" || step.do === "set") {
        for (const [name, def] of Object.entries(step.fields ?? {})) found.push({ lists, name, id, def, isSet: step.do === "set" });
      }
      if (step.to?.startsWith?.("row.")) found.push({ lists, name: step.to.slice(4), id });
      if (step.into) found.push({ lists, name: step.into, id, isInto: true });
      const inner = step.into ? [...lists, step.into] : lists;
      for (const list of listsOf(step)) visit(listAt(step, list.keys), inner);
    }
  };
  visit(bot.steps, []);
  return found;
}

/** The declared fields of a row, or nothing if the lists it is in are not declared. */
export const fieldsOf = (bot, lists) =>
  lists.reduce((fields, list) => fields?.[list]?.items?.fields, bot.output);

/** The type that fits how a field is filled. */
function typeFor({ def, isSet, isInto }) {
  if (isInto) return { type: "list", items: { type: "object", fields: {} } };
  if (isSet) {
    const type = { boolean: "boolean", number: Number.isInteger(def) ? "integer" : "number" }[typeof def];
    return { type: type ?? "string" };
  }
  if (!def) return { type: "string" };
  if (def.get === "count") return { type: "integer" };
  if (def.get === "exists") return { type: "boolean" };
  const isNumber = def.clean?.at?.(-1)?.number !== undefined;
  const type = isNumber ? "number" : /^attr:(href|src)$/.test(def.get) ? "url" : "string";
  return def.all ? { type: "list", items: { type } } : { type };
}

const isPlaceholder = (name) => /^new\d*$/.test(name);
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const isRead = (bot, name) => JSON.stringify(bot).includes(`\${row.${name}}`);

/** Declares the fields that steps fill since `before`, and fits the types that nobody chose. */
export function connect(before, bot) {
  const key = ({ lists, name }) => JSON.stringify([lists, name]);
  const old = new Map(fills(before).map((fill) => [key(fill), fill]));
  const now = fills(bot);
  for (const fill of now) {
    if (!fill.lists.length) bot.output ??= {};
    const declared = fieldsOf(bot, fill.lists);
    if (!declared) continue;
    const was = old.get(key(fill));
    if (!was) declared[fill.name] ??= typeFor(fill);
    else if (now.filter((other) => key(other) === key(fill)).length === 1 && same(declared[fill.name], typeFor(was))) {
      declared[fill.name] = typeFor(fill);
    }
  }
  for (const [gone, { lists, name }] of old) {
    const declared = fieldsOf(bot, lists);
    if (!isPlaceholder(name) || !declared?.[name] || now.some((fill) => key(fill) === gone) || isRead(bot, name)) continue;
    delete declared[name];
  }
}

/** A field was renamed in a step, where it has its new name already. */
export function renameFill(bot, lists, from, to) {
  const declared = fieldsOf(bot, lists);
  const isFilled = fills(bot).some((fill) => fill.name === from && same(fill.lists, lists));
  if (!declared?.[from] || isFilled || declared[to]) return;
  renameKey(declared, from, to);
  renameField(bot, lists, from, to);
}
