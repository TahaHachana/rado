// The bot or flow as JSON, and what can be done to it. What is said of steps here holds for the stages of a flow too.

/** Describes the format; see format.rs. */
export let format;
export function setFormat(described) {
  format = described;
}

/** Whether it is a flow, whose stages take the place of steps. */
export const isFlow = () => format?.list === "stages";

/** A text about a bot and its steps, in the words for a flow if it is one. */
export const say = (text) => (isFlow()
  ? text.replace(/\b([Ss])tep(s?)\b/g, (_, s, many) => `${s === "S" ? "Stage" : "stage"}${many}`).replace(/\bbot\b/g, "flow")
  : text);

/** The outermost steps, or those of an earlier version. */
export const stepsOf = (bot) => bot[format.list];

export const clone = (json) => structuredClone(json);

/** The path of a key or list item as rado writes it in problems. */
export function pathTo(path, key) {
  if (typeof key === "number") return `${path}[${key}]`;
  if (!/^[\p{L}\p{N}_-]+$/u.test(key)) return `${path}[${JSON.stringify(key)}]`;
  return path ? `${path}.${key}` : key;
}

/** What is at a path that `pathTo` made, or nothing. */
export function valueAt(json, path) {
  for (const [, index, quoted, name] of path.matchAll(/\[(\d+)\]|\[("(?:[^"\\]|\\.)*")\]|([^.[\]]+)/g)) {
    const key = index ?? name ?? JSON.parse(quoted);
    if (typeof json !== "object" || json === null || !Object.hasOwn(json, key)) return undefined;
    json = json[key];
  }
  return json;
}

/** Whether `path` is `outer` or in it. */
export const isIn = (path, outer) => path === outer || (path.startsWith(outer) && /[.[]/.test(path[outer.length]));

export const definition = (step) => format.steps.find((def) => def.name === step.do);

const holdsSteps = (shape) => shape.is === "step" || shape.is === "stage" || (shape.is === "list" && holdsSteps(shape.of));

/** The keys of a step that are edited in the list of steps, not in its form. */
export const stepKeys = (def) => def.keys.filter((key) => holdsSteps(key.shape));

/** The lists of steps that a step holds: the keys and indices to each, and a word for people. */
export function listsOf(step) {
  return stepKeys(definition(step) ?? { keys: [] }).flatMap((key, i) => {
    if (key.shape.of.is !== "list") return [{ keys: [key.name], word: i > 0 ? key.name : "" }];
    return (step[key.name] ?? []).map((_, n) => ({ keys: [key.name, n], word: n > 0 ? (isFlow() ? "then" : "or") : "first" }));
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
export function rows(bot, keys = [format.list], depth = 0, word = "", holder = undefined) {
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

const idsOf = (bot) => new Set(allSteps(stepsOf(bot)).map((step) => step.id));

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
    // A value as it is, rather than how to work it out.
    case "either": return blank(shape.of[shape.of[0].is === "object" ? 1 : 0]);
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
  // As the list of stages calls it: what is new.
  if (isFlow() && type === "store") step.only = ["new", "changed"];
  return step;
}

// Changes to the list of steps. Those that add or remove return the id of the step to select then, or a row's key.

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

/** Adds copies of steps after a row, and returns their ids. Those that the bot has already are made anew. */
export function paste(bot, row, steps) {
  const taken = idsOf(bot);
  const added = clone(steps);
  for (const step of allSteps(added)) {
    if (typeof step.id !== "string" || taken.has(step.id)) step.id = freshId(step.id || step.do, taken);
    else taken.add(step.id);
  }
  listAt(bot, row.keys, true).splice(row.step ? row.index + 1 : 0, 0, ...added);
  return added.map(({ id }) => id);
}

/** Takes steps out of their lists, which are all found first, since taking one out moves others. */
function takeOut(bot, taken) {
  const lists = taken.map((row) => listAt(bot, row.keys));
  taken.forEach(({ step }, i) => lists[i].splice(lists[i].indexOf(step), 1));
}

/** Removes steps, none of which is in another. */
export function remove(bot, removed) {
  const last = removed.at(-1);
  const steps = listAt(bot, last.keys);
  const gone = new Set(removed.map(({ step }) => step));
  const isLeft = (step) => !gone.has(step);
  const next = steps.slice(last.index + 1).find(isLeft) ?? steps.slice(0, last.index).findLast(isLeft);
  takeOut(bot, removed);
  // Where that list is now, if it has no steps any more.
  return next?.id ?? rows(bot).find((row) => listAt(bot, row.keys) === steps).key;
}

/** Removes an empty list, if it is one of alternatives. */
export function removeList(bot, row) {
  const [n] = row.keys.slice(-1);
  if (typeof n !== "number") return row.key;
  listAt(bot, row.keys.slice(0, -1)).splice(n, 1);
  return row.holder.key;
}

/** Moves a step up or down: in its list, or to the list before or after that in the same step. */
function move(bot, row, by) {
  const steps = listAt(bot, row.keys);
  let [to, index] = [steps, row.index + by];
  if (index < 0 || index >= steps.length) {
    if (!row.holder) return;
    const lists = listsOf(row.holder.step);
    const inner = row.keys.slice(row.holder.keys.length + 1);
    const next = lists[lists.findIndex((list) => String(list.keys) === String(inner)) + by];
    if (!next) return;
    to = listAt(row.holder.step, next.keys, true);
    index = by > 0 ? 0 : to.length;
  }
  steps.splice(row.index, 1);
  to.splice(index, 0, row.step);
}

/** Whether a place is in one of some steps. */
export const isInside = (to, rows) => rows.some((row) => [...row.keys, row.index].every((key, i) => to.keys[i] === key));

/** Moves steps before or after another, or to the end of the list that `to` is in if it stands for no step. */
export function moveTo(bot, moved, to, isAfter) {
  // Not into themselves.
  if (isInside(to, moved)) return;
  const steps = moved.map(({ step }) => step);
  const list = listAt(bot, to.keys, true);
  // What comes after them then.
  const next = to.step && list.slice(to.index + (isAfter ? 1 : 0)).find((step) => !steps.includes(step));
  takeOut(bot, moved);
  list.splice(next ? list.indexOf(next) : list.length, 0, ...steps);
}

/** Whether steps are in the same list, so that they can be moved by one place. */
export const areTogether = (rows) => rows.every((row) => String(row.keys) === String(rows[0].keys));

/** Moves steps of a list past the one before or after them. */
export function moveBy(bot, moved, by) {
  if (moved.length === 1) return move(bot, moved[0], by);
  const { keys } = moved[0];
  const index = by < 0 ? moved[0].index - 1 : moved.at(-1).index + 1;
  const step = listAt(bot, keys)[index];
  if (step) moveTo(bot, moved, { keys, index, step }, by > 0);
}

/** Moves steps into the one before them, or into that with the id `into` beside them. */
export function moveIn(bot, moved, into) {
  const [{ keys, index }] = moved;
  const at = into === undefined ? index - 1 : listAt(bot, keys).findIndex((step) => step.id === into);
  const holder = listAt(bot, keys)[at];
  const list = holder && listsOf(holder)[0];
  if (list) moveTo(bot, moved, { keys: [...keys, at, ...list.keys] });
}

/** Moves steps out of the one that holds them, to after that. */
export function moveOut(bot, moved) {
  const { holder } = moved[0];
  if (holder) moveTo(bot, moved, holder, true);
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
  renameReferences(stepsOf(bot), "input", from, to);
  renameReferences(bot.settings, "input", from, to);
}

/**
 * Changes what fills or reads an output field. `lists` are the list fields that it is in, since the row in a loop with
 * `into` is an item of its list.
 */
export function renameField(bot, lists, from, to) {
  // In a flow, the fields come from its bots.
  if (isFlow()) return;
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

/** What fills fields of the row: `{ lists, name, id, def, isInto, isFile }`, where `lists` is as for `renameField`. */
export function fills(bot) {
  const found = [];
  const visit = (steps, lists) => {
    for (const step of steps) {
      const { id } = step;
      if (step.do === "extract" || step.do === "set") {
        for (const [name, def] of Object.entries(step.fields ?? {})) found.push({ lists, name, id, def, isSet: step.do === "set" });
      }
      if (step.to?.startsWith?.("row.")) found.push({ lists, name: step.to.slice(4), id, isFile: /^(download|screenshot|pdf)$/.test(step.do) });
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
function typeFor({ def, isSet, isInto, isFile }) {
  if (isFile) return { type: "file" };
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
  return def.all || def.get === "text_nodes" ? { type: "list", items: { type } } : { type };
}

const isPlaceholder = (name) => /^new\d*$/.test(name);
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const isRead = (bot, name) => JSON.stringify(bot).includes(`\${row.${name}}`);

/** Declares the fields that steps fill since `before`, and fits the types that nobody chose. */
export function connect(before, bot) {
  if (isFlow()) return;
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
  if (isFlow()) return;
  const declared = fieldsOf(bot, lists);
  const isFilled = fills(bot).some((fill) => fill.name === from && same(fill.lists, lists));
  if (!declared?.[from] || isFilled || declared[to]) return;
  renameKey(declared, from, to);
  renameField(bot, lists, from, to);
}
