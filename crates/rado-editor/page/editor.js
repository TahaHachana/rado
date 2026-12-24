// The editor's page: what is shown, and talking with rado. What comes from bots and sites is only ever set as text
// (SAF-4).

import * as forms from "./form.js";
import { make } from "./make.js";
import * as model from "./model.js";
import { Tree } from "./tree.js";

const $ = (id) => document.getElementById(id);

/** What the tab shows. The draft is the bot with changes that may not be saved yet, because it is not valid. */
let draft = null;
let version = 0;
let selected = null;
let problems = [];

// Talking with rado.

const waiting = new Map();
let socket;
let calls = 0;

function connect() {
  const token = location.hash.slice(1);
  if (!token) return complain("This address is not complete. Open the one that rado edit printed.");
  socket = new WebSocket(`ws://${location.host}/socket`, ["rado", token]);
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (message.method) return told[message.method]?.(message.params);
    const { resolve, reject } = waiting.get(message.id) ?? {};
    waiting.delete(message.id);
    if (message.error) reject?.(new Error(message.error.message));
    else resolve?.(message.result);
  };
  socket.onclose = () => {
    for (const { reject } of waiting.values()) reject(new Error("rado does not answer"));
    waiting.clear();
    complain("Not connected: rado edit has ended, or this address is of an earlier one.");
    setTimeout(connect, 1000);
  };
}

function ask(method, params = {}) {
  return new Promise((resolve, reject) => {
    if (socket?.readyState !== WebSocket.OPEN) return reject(new Error("rado does not answer"));
    const id = ++calls;
    waiting.set(id, { resolve, reject });
    socket.send(JSON.stringify({ jsonrpc: "2.0", id, method, params }));
  });
}

const told = {
  state({ file, bot, version: now, format, window }) {
    complain("");
    model.setFormat(format);
    $("file").textContent = file;
    $("create").hidden = bot !== null;
    $("bot").hidden = bot === null;
    // After a lost connection, a draft of the same version goes on.
    if (bot && (!draft || now !== version)) told.bot({ bot, version: now });
    told.window(window);
  },
  bot({ bot, version: now }) {
    draft = bot;
    version = now;
    problems = [];
    show();
  },
  window({ state, errors = [], ignoredSettings = [] }) {
    const words = {
      closed: draft ? "Chrome is closed" : "",
      opening: "Chrome is opening",
      open: "Chrome is open",
      failed: "Chrome is not open",
    };
    const ignored = ignoredSettings.length ? `, without the settings ${ignoredSettings.join(", ")}` : "";
    $("window").textContent = words[state] + ignored;
    $("open-window").hidden = !draft || (state !== "closed" && state !== "failed");
    complain(errors.map((error) => error.message).join("\n"));
  },
};

function complain(text) {
  $("problem").textContent = text;
  $("problem").hidden = !text;
}

// Saving. One change is sent at a time, and always the latest.

let isSending = false;
let isChanged = false;

async function save() {
  isChanged = true;
  if (isSending) return;
  isSending = true;
  try {
    while (isChanged) {
      isChanged = false;
      const said = await ask("change", { bot: draft, version });
      version = said.version;
      if (!isChanged) {
        problems = said.problems;
        complain("");
        showTree();
        mark();
      }
    }
  } catch (error) {
    complain(error.message);
    $("saved").textContent = "Not saved";
  }
  isSending = false;
}

// Showing.

const sections = [
  { section: "Inputs", key: "/inputs", path: "inputs", keys: ["inputs"] },
  { section: "Output", key: "/output", path: "output", keys: ["output"] },
  { section: "Settings", key: "/settings", path: "settings", keys: ["name", "settings"] },
].map((row) => ({ depth: 0, word: "", ...row }));

const rows = () => [...sections, ...model.rows(draft)];
const selectedRow = () => rows().find((row) => row.key === selected);

const tree = new Tree($("tree"), {
  select(key) {
    select(key);
    tree.focus();
  },
  keys: {
    Enter: () => focusForm(),
    F2: () => focusForm(),
    Insert: () => act("add"),
    "+": () => act("add"),
    Delete: () => act("remove"),
    "Ctrl+d": () => act("copy"),
    "Alt+ArrowUp": () => act("up"),
    "Alt+ArrowDown": () => act("down"),
    "Alt+ArrowRight": () => act("in"),
    "Alt+ArrowLeft": () => act("out"),
  },
});

function show() {
  $("name").textContent = draft.name;
  document.title = `${draft.name} - rado`;
  if (!selectedRow()) selected = model.rows(draft)[0].key;
  showTree();
  showForm();
}

function select(key) {
  if (key === selected) return;
  selected = key;
  showTree();
  showForm();
}

/** The rows that a problem is in: the innermost, and those around it. */
function rowOf(path) {
  const inside = rows().filter((row) => (row.section ? row.keys.some((key) => model.isIn(path, key)) : model.isIn(path, row.path)));
  return inside.at(-1);
}

function showTree() {
  const wrong = new Set();
  for (const { path } of problems) for (let row = rowOf(path); row; row = row.holder) wrong.add(row.key);
  tree.show(rows(), selected, wrong);
  $("saved").textContent = problems.length ? `Not saved: ${problems.length} problem${problems.length === 1 ? "" : "s"}` : "Saved";
  $("problems").replaceChildren(...problems.map(({ path, message, suggestion }) => {
    const row = rowOf(path);
    const text = `${message}${suggestion ? `; did you mean ${suggestion}?` : ""}`;
    const go = () => {
      if (row) select(row.key);
      focusPath(path);
    };
    return make("li", {}, make("button", { type: "button", onclick: go }, `${row?.step?.id ?? row?.section ?? "bot"}: ${text}`));
  }));
}

/** Whether controls are being replaced. One that loses the focus by that has nothing to apply. */
let isShowing = false;

function showForm() {
  const { id, selectionStart, selectionEnd } = document.activeElement ?? {};
  const row = selectedRow();
  $("json-switch").hidden = !row.step;
  isShowing = true;
  $("form").replaceChildren(...formOf(row));
  isShowing = false;
  const again = id && $("form").contains($(id)) && $(id);
  if (again) {
    again.focus();
    if (again.tagName === "TEXTAREA" && selectionStart !== undefined) again.setSelectionRange(selectionStart, selectionEnd);
  }
  mark();
}

function formOf(row) {
  const at = {
    path: row.step ? row.path : "",
    complain,
    focus: focusPath,
    renamed,
    changed: (anew) => isShowing || changed(row, anew),
  };
  if (row.section) {
    const keys = format().filter((key) => row.keys.includes(key.name));
    return [make("h2", {}, row.section), ...forms.object({ name: "Bot", keys }, draft, at)];
  }
  if (!row.step) return [make("h2", {}, "No steps"), make("p", {}, "Add the first with the button above, or with +.")];
  const def = model.definition(row.step);
  const isJson = $("as-json").checked;
  const title = make("h2", {}, make("code", {}, row.step.do));
  if (isJson || !def) return [title, jsonForm(row)];
  return [title, make("p", { class: "help" }, def.help), ...forms.stepForm(row.step, def, at)];
}

const format = () => model.format.bot;

/** A step as JSON, with those in it. */
function jsonForm(row) {
  const text = make("textarea", { id: "json", class: "code", rows: 16, spellcheck: "false", "aria-label": "The step as JSON" });
  text.value = JSON.stringify(row.step, null, 2);
  const apply = () => {
    let step;
    try {
      step = JSON.parse(text.value);
      if (typeof step !== "object" || step === null || Array.isArray(step)) throw new Error("a step is an object");
    } catch (error) {
      return complain(`That is not a step: ${error.message}`);
    }
    complain("");
    model.listAt(draft, row.keys)[row.index] = step;
    selected = step.id;
    changed(undefined, true);
  };
  return make("div", { "data-path": row.path }, text, make("button", { type: "button", onclick: apply }, "Apply"));
}

/** Shows and saves a change. `row` is the one whose form it was made in. */
function changed(row, anew = false) {
  if (row?.step && row.step.id !== row.key) {
    if (model.rows(draft).filter((other) => other.key === row.step.id).length > 1) {
      complain(`There is a step ${row.step.id} already`);
      row.step.id = row.key;
      return showForm();
    }
    if (selected === row.key) selected = row.step.id;
    row.key = row.step.id;
  }
  $("name").textContent = draft.name;
  document.title = `${draft.name} - rado`;
  showTree();
  if (anew) showForm();
  save();
}

/** An input or an output field has another name. */
function renamed(path, from, to) {
  if (path === model.pathTo("inputs", from)) return model.renameInput(draft, from, to);
  const lists = path.match(/^output((?:\.[^.[]+\.items\.fields)*)(?:\.[^.[]+|\[.+\])$/)?.[1];
  if (lists === undefined) return;
  model.renameField(draft, lists.split(".items.fields").map((name) => name.slice(1)).filter(Boolean), from, to);
}

/** Says at the controls what is wrong. */
function mark() {
  for (const said of $("form").querySelectorAll(".wrong-here")) said.remove();
  for (const input of $("form").querySelectorAll("[aria-invalid]")) input.removeAttribute("aria-invalid");
  for (const { path, message, suggestion } of problems) {
    const field = fieldAt(path);
    if (!field) continue;
    field.querySelector("input, select, textarea")?.setAttribute("aria-invalid", "true");
    field.append(make("p", { class: "wrong-here" }, `${message}${suggestion ? `; did you mean ${suggestion}?` : ""}`));
  }
}

/** The innermost part of the form that a path is in. */
function fieldAt(path) {
  const fields = [...$("form").querySelectorAll("[data-path]")].filter((field) => model.isIn(path, field.dataset.path));
  return fields.sort((a, b) => a.dataset.path.length - b.dataset.path.length).at(-1);
}

const controls = "input, select, textarea, button";

function focusPath(path, prefix = "in:") {
  const control = $(prefix + path) ?? fieldAt(path)?.querySelector(controls) ?? $("form").querySelector(controls);
  control?.focus();
  control?.select?.();
}

function focusForm() {
  $("form").querySelector(controls)?.focus();
}

// Doing.

const actions = {
  remove: model.remove,
  copy: model.copy,
  up: (bot, row) => model.move(bot, row, -1),
  down: (bot, row) => model.move(bot, row, 1),
  in: model.moveIn,
  out: model.moveOut,
};

function act(name) {
  const row = selectedRow();
  if (name === "add") return pick();
  if (row.section) return;
  const before = JSON.stringify(draft);
  selected = actions[name](draft, row);
  if (JSON.stringify(draft) === before) return;
  changed(undefined, true);
  tree.focus();
}

$("toolbar").addEventListener("click", ({ target }) => {
  const name = target.closest("button")?.dataset.act;
  if (name) act(name);
});

/** Asks for the type of a new step. */
function pick() {
  const add = (type) => {
    $("types").close();
    const row = selectedRow();
    // From a section, at the end.
    const at = row.section ? model.rows(draft).filter((row) => row.depth === 0).at(-1) : row;
    selected = model.insert(draft, at, model.newStep(draft, type));
    changed(undefined, true);
    // The id is there already, so the first thing to fill in is after it.
    const fields = [...$("form").querySelectorAll(controls)];
    (fields[1] ?? fields[0])?.focus();
  };
  $("type-list").replaceChildren(...model.format.steps.map((def) =>
    make("button", { type: "button", onclick: () => add(def.name) }, make("code", {}, def.name), " ", make("span", {}, def.help))));
  $("type-filter").value = "";
  $("types").showModal();
  $("type-filter").focus();
}

const shownTypes = () => [...$("type-list").children].filter((button) => !button.hidden);

$("type-filter").addEventListener("input", () => {
  const words = $("type-filter").value.toLowerCase().split(/\s+/);
  const matches = (button) => words.every((word) => button.textContent.toLowerCase().includes(word));
  for (const button of $("type-list").children) button.hidden = !matches(button);
  // Those whose name starts so come first.
  const [first] = words;
  const starts = (button) => button.firstChild.textContent.startsWith(first);
  $("type-list").prepend(...[...$("type-list").children].filter(starts));
});

$("types").addEventListener("keydown", (event) => {
  const shown = shownTypes();
  const at = shown.indexOf(document.activeElement);
  if (event.key === "Enter" && at < 0) shown[0]?.click();
  else if (event.key === "ArrowDown") (shown[at + 1] ?? shown[0])?.focus();
  else if (event.key === "ArrowUp") (at > 0 ? shown[at - 1] : $("type-filter")).focus();
  else return;
  event.preventDefault();
});

$("form").addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  // Leaving a field applies it.
  tree.focus();
});

$("as-json").addEventListener("change", showForm);

$("create").addEventListener("submit", async (event) => {
  event.preventDefault();
  try {
    await ask("create", Object.fromEntries(new FormData(event.target)));
  } catch (error) {
    complain(error.message);
  }
});
$("open-window").addEventListener("click", () => ask("openWindow").catch((error) => complain(error.message)));

connect();
