// Brings two changes of one bot together (EDT-2), step by step.

import { allSteps, clone, format, listAt, listsOf, say, stepsOf } from "./model.js";

/** Keys whose object is a list of names that the bot chooses, in an order that counts. */
const named = new Set(["inputs", "output", "fields", "vars", "headers"]);

/** JSON that is the same for the same value. */
function normal(json, key) {
  if (Array.isArray(json)) return json.map((item) => normal(item));
  if (json === null || typeof json !== "object") return json;
  const entries = Object.entries(json).map(([key, value]) => [key, normal(value, key)]);
  return named.has(key) ? entries : entries.sort(([a], [b]) => (a < b ? -1 : 1));
}

export const same = (a, b, key) => JSON.stringify(normal(a, key)) === JSON.stringify(normal(b, key));

/** A step without the steps in it. */
function own(step) {
  const alone = { ...step };
  for (const list of listsOf(step)) delete alone[list.keys[0]];
  return alone;
}

/** Which steps there are and where, as text. */
const outline = (steps, tell = () => "", indent = "") =>
  steps.map((step) => {
    const inner = listsOf(step).map((list) => `${indent}  ${list.keys.join(" ")}:\n${outline(listAt(step, list.keys), tell, `${indent}    `)}`);
    return `${indent}${step.id}${tell(step)}\n${inner.join("")}`;
  }).join("");

const parts = ["name", "inputs", "output", "settings"];

/**
 * `mine` and `theirs` with what both changed since `base`. What both changed in different ways is returned as
 * `conflicts`, which have a `key`, and texts of both for people. `choices` says for each key whether to take mine.
 */
export function merge(base, mine, theirs, choices = {}) {
  const conflicts = [];
  /** Takes the one that was changed. */
  const pick = (key, what, [was, here, there], text = (json) => JSON.stringify(json, null, 2) ?? "", inKey) => {
    if (same(here, there, inKey) || same(was, here, inKey)) return there;
    if (same(was, there, inKey)) return here;
    conflicts.push({ key, what, mine: text(here), theirs: text(there) });
    return choices[key] ? here : there;
  };

  const merged = clone(theirs);
  for (const part of parts) {
    const value = pick(part, part, [base[part], mine[part], theirs[part]], undefined, part);
    if (value === undefined) delete merged[part];
    else merged[part] = clone(value);
  }

  const byId = (bot) => new Map(allSteps(stepsOf(bot)).map((step) => [step.id, step]));
  const [was, here, there] = [base, mine, theirs].map(byId);
  const isChanged = (step) => !was.has(step.id) || !same(own(was.get(step.id)), own(step));
  /** A step that one changed and the other deleted makes the lists differ in what counts. */
  const lost = (steps, others) => [...steps.values()].some((step) => was.has(step.id) && !others.has(step.id) && isChanged(step));
  const lists = [base, mine, theirs].map((bot) => outline(stepsOf(bot)));
  const tell = (step) => (isChanged(step) ? (was.has(step.id) ? " (changed)" : " (new)") : "");
  let order;
  if (lost(here, there) || lost(there, here)) {
    conflicts.push({ key: "/steps", what: say("steps"), mine: outline(stepsOf(mine), tell), theirs: outline(stepsOf(theirs), tell) });
    order = choices["/steps"] ? mine : theirs;
  } else if (lists[0] !== lists[1] && lists[0] !== lists[2] && lists[1] !== lists[2]) {
    conflicts.push({ key: "/steps", what: say("steps"), mine: outline(stepsOf(mine), tell), theirs: outline(stepsOf(theirs), tell) });
    order = choices["/steps"] ? mine : theirs;
  } else {
    order = lists[0] === lists[1] ? theirs : mine;
  }
  merged[format.list] = clone(stepsOf(order));
  for (const step of allSteps(stepsOf(merged))) {
    const all = [was, here, there].map((steps) => steps.get(step.id));
    if (!all[1] || !all[2]) continue;
    const value = pick(`step ${step.id}`, say(`step `) + step.id, all.map((step) => step && own(step)));
    const held = listsOf(step).map((list) => list.keys[0]);
    for (const key of Object.keys(step)) if (!held.includes(key)) delete step[key];
    // Another type may hold no steps.
    const kept = Object.fromEntries(held.map((key) => [key, step[key]]).filter(([, steps]) => steps !== undefined));
    for (const key of held) delete step[key];
    Object.assign(step, clone(value));
    const holds = new Set(listsOf({ ...step, ...kept }).map((list) => list.keys[0]));
    for (const [key, steps] of Object.entries(kept)) if (holds.has(key)) step[key] = steps;
  }
  return { merged, conflicts };
}
