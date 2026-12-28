// The editor's page: what is shown, and talking with rado. What comes from bots and sites is only ever set as text
// (SAF-4).

import { Choices, givenBy, inputsOf, valueOf } from "./fields.js";
import * as forms from "./form.js";
import { ListDrag } from "./list-drag.js";
import { make } from "./make.js";
import { merge, same } from "./merge.js";
import { icon, kindOf, kinds, titleOf } from "./icons.js";
import { Menu } from "./menu.js";
import * as model from "./model.js";
import { Past } from "./past.js";
import { showPicked } from "./pick.js";
import { Run, placeIn } from "./run.js";
import "./split.js";
import { Site } from "./site.js";
import { chooseTab, walkTabs } from "./tabs.js";
import { Graph } from "./graph.js";
import { Tree } from "./tree.js";

const $ = (id) => document.getElementById(id);

/** What the tab shows. The draft is the bot with changes that may not be saved yet, because it is not valid. */
let draft = null;
/** The bot as rado has it, which the draft was made from. */
let base = null;
let version = 0;
/** The key of the selected step, whose form shows. */
let selected = null;
/** The keys of steps that are selected beside it, and of the one that a range starts from. */
let others = new Set();
let from = null;
/** Which form shows: that of the selected step, or the key of a part of the bot. */
let part = "step";
let problems = [];
/** What the bot does for nothing, though it is valid. */
let warnings = [];
/**
 * What was typed and cannot be read, so that it is not in the draft: the `text`, a `message`, the key of its `row`, the
 * path in that (`rest`, empty for the step as JSON), and what `was` there as JSON.
 */
let unread = [];

/** The fields of rows after each stage of a flow, by its id, and the bots that it can have. */
let gives = {};
let bots = [];
/** Values that the fields had in the last run of the flow, by stage. */
let samples = {};
/** The fields of the last stage, as of the last flow that had them. The output follows them if it is the same. */
let atEnd = {};

/** The file that is open, and what was made of the others that were: a flow, and bots that were opened from it. */
let shownFile = null;
const left = new Map();

/** The texts of the page that say something else for a flow. */
const worded = ["steps", "step", "step-menu", "types", "outside", "run"].flatMap((id) => {
  const found = [];
  const texts = document.createTreeWalker($(id), NodeFilter.SHOW_TEXT);
  while (texts.nextNode()) {
    const text = texts.currentNode;
    if (!text.parentElement.closest("[data-act=open]")) found.push([text.data, (said) => (text.data = said)]);
  }
  for (const element of [$(id), ...$(id).querySelectorAll("*")]) {
    for (const name of ["title", "aria-label", "placeholder"]) {
      if (element.hasAttribute(name)) found.push([element.getAttribute(name), (said) => element.setAttribute(name, said)]);
    }
  }
  return found;
});

// Talking with rado.

const waiting = new Map();
let socket;
let calls = 0;

function connect() {
  const token = location.hash.slice(1);
  if (!token) return complain("This address is not complete. Open the one that rado edit printed.");
  socket = new WebSocket(`ws://${location.host}/socket`, ["rado", token]);
  socket.onmessage = ({ data }) => {
    if (typeof data !== "string") return site.draw(data);
    const message = JSON.parse(data);
    if (message.method) return told[message.method]?.(message.params);
    const { resolve, reject } = waiting.get(message.id) ?? {};
    waiting.delete(message.id);
    if (message.error) reject?.(Object.assign(new Error(message.error.message), { code: message.error.code }));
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

/** Tells rado something that has no answer. */
function tell(method, params) {
  if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify({ jsonrpc: "2.0", method, params }));
}

function send(bytes) {
  if (socket?.readyState === WebSocket.OPEN) socket.send(bytes);
}

const told = {
  state({ file, back, from, gives: given, bot, warnings, version: now, outside, format, window, site: pages, run: now_, rows, files, session, store, did, breakpoints, values }) {
    complain("");
    model.setFormat(format);
    dress();
    if (file !== shownFile) turnTo(file);
    gives = given ?? {};
    $("back").hidden = !back;
    $("back").textContent = `← ${back}`;
    told.from(from);
    if (model.isFlow()) findBots(), findSamples();
    $("file").textContent = file;
    $("create").hidden = bot !== null;
    // What was typed there stays.
    $("create").elements.name.defaultValue = file.split(/[\\/]/).at(-1).replace(/\.json$/i, "");
    $("bot").hidden = bot === null;
    // After a lost connection, a draft of the same version goes on.
    if (bot && (!draft || now !== version)) told.bot({ bot, version: now, warnings });
    else if (draft) save();
    // Its bots may have changed since it was read, and a new one has no stage yet.
    if (model.isFlow() && draft) save();
    const failure = draft && goToStep();
    told.window(window);
    // A flow has none of its own.
    site.show(model.isFlow() ? null : pages);
    told.outside(outside);
    run.setBreakpoints(breakpoints);
    run.setValues(values);
    run.allRows(rows);
    run.setFiles(files);
    run.setSession(session);
    run.setStore(store);
    run.setDid(did);
    run.show(now_);
    showFailed();
    if (failure) run.toFailure(failure.step, failure.at);
  },
  run(now) {
    // What was picked is on a page that is gone then.
    if (now.state === "starting") $("pick-panel").replaceChildren($("pick-help").content.cloneNode(true));
    if (now.state !== "paused") site.beside.close();
    const isOver = now.state === "ended" && run.now.state !== "ended";
    run.show(now);
    if (isOver && model.isFlow()) findSamples(), run.after.soon();
    if (isOver && !document.querySelector("[data-panel=past]").hidden) past.list();
  },
  rows: (rows) => (rows.rows.length ? run.newRows(rows) : run.allRows(rows)),
  files: (files) => (files.files.length ? run.moreFiles(files) : run.setFiles(files)),
  session: (session) => run.setSession(session),
  store: (store) => run.setStore(store),
  did(did) {
    run.setDid(did);
    showFailed();
  },
  log: (line) => run.log(line),
  picked: (about) => showPick(about),
  site(about) {
    if (model.isFlow()) return;
    site.show(about);
    // It is beside the element then.
    if (about && !$("pick-panel").hidden) run.view("rows");
  },
  complaint: (text) => complain(text),
  breakpoints: (all) => run.setBreakpoints(all),
  values(values) {
    run.setValues(values);
    if (model.isFlow()) run.after.again();
  },
  bot({ bot, version: now, warnings: found, gives: given }) {
    warnings = found;
    if (given) gives = given;
    // With a draft that was left, this is as it was then.
    if (model.isFlow() && !(draft && same(bot, base))) atEnd = fieldsAtEnd(bot);
    if (!draft) {
      version = now;
      [draft, base, applied] = [bot, model.clone(bot), JSON.stringify(bot)];
      return show();
    }
    const row = shownRow();
    const typing = document.activeElement;
    const isTyping = typing?.applied !== undefined && typing.value !== typing.applied;
    if (isTyping && row && isTouched(row, bot)) typing.dispatchEvent(new Event("change"));
    // Not before, or the draft would be sent as if it was made from this.
    version = now;
    bring(bot);
  },
  /** A bot of the flow was changed, which can make it valid or not. */
  bots() {
    if (!model.isFlow()) return;
    save();
    findBots();
  },
  /** The rows of the flow that a bot can be tried with. */
  from(from) {
    const rows = from?.rows ?? [];
    $("from").hidden = rows.length < 2;
    $("from").lastElementChild.replaceChildren(...rows.map(({ number, text }, i) => make("option", { value: i }, `row ${number}: ${text}`)));
    $("from").lastElementChild.value = from?.row ?? 0;
  },
  /** The file is no bot any more. */
  outside(message) {
    $("outside").firstElementChild.textContent = message ?? "";
    $("outside").hidden = !message;
    // It was mended, so what could not be saved can be now.
    if (!message && draft && !same(draft, base)) save();
  },
  window({ state, errors = [], ignoredSettings = [], isOwn = false }) {
    const words = {
      closed: draft && !model.isFlow() ? "Chrome is closed" : "",
      opening: "Chrome is opening",
      open: ignoredSettings.length ? "Chrome is open" : "",
      failed: "Chrome is not open",
    };
    const ignored = ignoredSettings.length ? `, without the settings ${ignoredSettings.join(", ")}` : "";
    $("window").textContent = words[state] && words[state] + ignored;
    $("window").dataset.state = state;
    $("to-editor").hidden = !isOwn;
    $("open-window").hidden = !draft || model.isFlow() || (state !== "closed" && state !== "failed");
    complain(errors.map((error) => error.message).join("\n"));
  },
};

/** Shows what is for flows, or for bots, in their words. */
function dress() {
  const isFlow = model.isFlow();
  if ($("bot").classList.contains("flow") === isFlow) return;
  document.body.classList.toggle("flow", isFlow);
  $("bot").classList.toggle("flow", isFlow);
  for (const [text, set] of worded) set(model.say(text));
  // The words in the menu are other ones too.
  showAsGraph(wantsGraph);
}

/** Leaves the file that was open for another. What is not saved yet comes back with it. */
function turnTo(file) {
  if (draft) left.set(shownFile, { draft, base, applied, done, undone, selected, part, atEnd, unread });
  shownFile = file;
  const fresh = { draft: null, base: null, applied: "", done: [], undone: [], selected: null, part: "step", atEnd: {}, unread: [] };
  samples = {};
  toGive = null;
  ({ draft, base, applied, done, undone, part, selected, atEnd, unread } = left.get(file) ?? fresh);
  choose(selected);
  [problems, warnings] = [[], []];
  extracts.clear();
  // What is typed in the form of the other file is not for this one.
  isShowing = true;
  $("form").replaceChildren();
  isShowing = false;
  isChoosing = false;
  for (const dialog of document.querySelectorAll("dialog[open]")) dialog.close();
  run.older = undefined;
  run.view("rows");
}

function complain(text) {
  $("problem").textContent = text;
  $("problem").hidden = !text;
}

/** Whether somebody else changed what a row's form shows. */
function isTouched(row, bot) {
  if (row.section) return row.keys.some((key) => !same(base[key], bot[key], key));
  const find = (bot) => model.rows(bot).find((other) => other.key === row.key)?.step;
  return !same(find(base), find(bot));
}

/** Goes on from what somebody else made of the bot, with what is not saved yet. */
function bring(theirs, choices) {
  const { merged, conflicts } = merge(base, draft, theirs, choices);
  if (conflicts.length && !choices) return settle(theirs, conflicts);
  isChoosing = false;
  const hasOwn = !same(draft, base);
  // What was taken over is no change of the person's, so there is nothing to undo.
  [draft, base, applied] = [merged, model.clone(theirs), JSON.stringify(merged)];
  if ($("conflicts").open) $("conflicts").close();
  if (!hasOwn) problems = [];
  show();
  if (hasOwn) save();
}

/** Asks which of two changes to keep. Until then nothing is saved. */
function settle(theirs, conflicts) {
  isChoosing = true;
  const side = (key, value, title, text) =>
    make("label", {}, make("input", { type: "radio", name: key, value, required: true }), ` ${title}`, make("pre", {}, text || "deleted"));
  $("conflict-list").replaceChildren(...conflicts.map(({ key, what, mine, theirs }) =>
    make("fieldset", {}, make("legend", {}, what), side(key, "mine", "Mine", mine), side(key, "theirs", "The other", theirs))));
  $("conflicts").querySelector("form").onsubmit = (event) => {
    event.preventDefault();
    const chosen = [...new FormData(event.target)].map(([key, value]) => [key, value === "mine"]);
    bring(theirs, Object.fromEntries(chosen));
  };
  if (!$("conflicts").open) $("conflicts").showModal();
}

let isChoosing = false;
// It cannot be put off, since nothing could be saved meanwhile.
// Chrome closes it at the second Escape all the same.
$("conflicts").addEventListener("cancel", (event) => event.preventDefault());
$("conflicts").addEventListener("close", () => isChoosing && $("conflicts").showModal());

// Undoing.

/** The changes that can be undone, and those that were: the bot before and after, and what was selected. */
let undone = [];
let done = [];
/** The draft after the last change. */
let applied = "";

/** Takes back a change, or makes it again, in what the bot is now. */
function goBack(from, to, isUndo) {
  const change = from.pop();
  if (!change) return;
  const [was, will] = isUndo ? [change.after, change.before] : [change.before, change.after];
  const { merged, conflicts } = merge(JSON.parse(was), JSON.parse(will), draft);
  if (conflicts.length) {
    from.push(change);
    return complain(`This cannot be ${isUndo ? "undone" : "redone"}: ${conflicts.map(({ what }) => what).join(", ")} changed since.`);
  }
  to.push(change);
  toGive = null;
  draft = merged;
  applied = JSON.stringify(draft);
  if (isUndo) {
    ({ part } = change);
    choose(change.selected);
  }
  show();
  save();
}

/** The buttons for that are off when they would do nothing. */
function showHistory() {
  const buttons = [["undo", done], ["redo", undone]].map(([name, changes]) => {
    const button = $("toolbar").querySelector(`[data-act=${name}]`);
    const hadFocus = button === document.activeElement;
    button.disabled = !changes.length;
    return { button, hadFocus };
  });
  // Whoever uses the keyboard goes on at the other.
  if (buttons.some(({ button, hadFocus }) => hadFocus && button.disabled)) buttons.find(({ button }) => !button.disabled)?.button.focus();
}

// What was typed and cannot be read (EDT-2).

const restOf = (row, path) => (row.step ? path.slice(row.path.length) : path);
const unreadAt = (row, rest) => unread.find((one) => one.row === row.key && one.rest === rest);

/** Those that are for something that is there, as problems. */
function unreadNow() {
  if (!unread.length) return [];
  const all = [...sections, ...rows()];
  const found = unread.map((one) => ({ one, row: all.find(({ key }) => key === one.row) }));
  // A value that is another by now needs it no more. That of a deleted step may come back with it.
  const isGone = ({ one, row }) => row && one.rest && JSON.stringify(model.valueAt(draft, pathOf(one, row))) !== one.was;
  unread = found.filter((each) => !isGone(each)).map(({ one }) => one);
  return found.filter((each) => each.row && !isGone(each)).map(({ one, row }) => ({ path: pathOf(one, row), message: one.message, isStep: !one.rest }));
}

const pathOf = ({ rest }, row) => (row.step ? row.path + rest : rest);

/** Keeps what was typed at a place, or forgets it without a `message`. */
function setUnread(row, rest, text, message) {
  const old = unreadAt(row, rest);
  if (!old && !message) return;
  unread = unread.filter((one) => one !== old);
  if (message) unread.push({ row: row.key, rest, text, message, was: JSON.stringify(rest ? model.valueAt(draft, pathOf({ rest }, row)) : row.step) });
  showTree();
  mark();
}

/** Whether something would be lost with the tab. */
function isUnsaved() {
  const typing = document.activeElement;
  if (typing?.applied !== undefined && typing.value !== typing.applied) return true;
  const isOpen = draft !== null && (!same(draft, base) || unreadNow().length > 0);
  return isOpen || [...left].some(([file, one]) => file !== shownFile && one.draft && (!same(one.draft, one.base) || one.unread.length > 0));
}

window.addEventListener("beforeunload", (event) => isUnsaved() && event.preventDefault());

// Saving. One change is sent at a time, and always the latest.

let isSending = false;
let isChanged = false;

async function save(replace = false) {
  isChanged = true;
  if (isSending || isChoosing) return;
  isSending = true;
  // What it says is not so yet.
  $("saved").setAttribute("aria-busy", true);
  let isRefused = false;
  // Of all answers, as only the last one is shown.
  let isNew = false;
  try {
    while (isChanged && !isChoosing) {
      isChanged = false;
      const [sentVersion, sentFile] = [version, shownFile];
      const said = await ask("change", { bot: draft, version, replace });
      // It is about a file that is not open any more.
      if (shownFile !== sentFile) continue;
      isNew ||= Boolean(said.gives) && !same(said.gives, gives);
      if (said.gives) ({ gives } = said);
      // Something newer may have come from elsewhere meanwhile, which counts on from this.
      if (version === sentVersion) {
        version = said.version;
        if (said.bot) base = said.bot;
      }
      if (!isChanged) {
        problems = said.problems;
        warnings = said.warnings ?? [];
        complain("");
        if (said.bot && !same(said.bot, draft)) {
          // Written in another way, such as with defaults.
          draft = model.clone(said.bot);
          applied = JSON.stringify(draft);
          showForm();
        }
        if (giveLate() || follow()) isChanged = true;
        if (isNew) refreshForm();
        isNew = false;
        showTree();
        mark();
        if (model.isFlow()) run.after.again();
      }
    }
  } catch (error) {
    $("saved").textContent = "Not saved";
    // What somebody else made of it comes on its own, and then this is tried again.
    if (error.code !== 2) complain(error.message);
    // That may have come before the answer did.
    else isRefused = isChanged;
  }
  isSending = false;
  $("saved").removeAttribute("aria-busy");
  if (isRefused) save();
}

// The fields of a flow (EDT-21).

const fieldsAtEnd = (flow) => gives[model.stepsOf(flow).at(-1)?.id] ?? {};

/** What was done for the person belongs to the change that it comes from, and is undone with it. */
function addToLast() {
  const after = JSON.stringify(draft);
  if (done.length && done.at(-1).after === applied) done.at(-1).after = after;
  applied = after;
}

/** Gives the bot that was just chosen what is only known now. */
function giveLate() {
  const row = model.isFlow() && toGive !== null && rows().find((row) => row.key === toGive);
  toGive = null;
  if (!row || !giveInputs(row)) return false;
  addToLast();
  refreshForm();
  return true;
}

/** Lets the output be what the last stage gives, unless the person made something else of it. Returns whether it changed. */
function follow() {
  // While something else is wrong, it is not known.
  if (!model.isFlow() || problems.some(({ path }) => !model.isIn(path, "output"))) return false;
  const [was, now] = [atEnd, fieldsAtEnd(draft)];
  atEnd = now;
  if (same(was, now) || !same(draft.output ?? {}, was)) return false;
  draft.output = model.clone(now);
  addToLast();
  if (part === "/output") refreshForm();
  return true;
}

/** Whether the form is older than what is known. */
let isStale = false;
/** Whether a button of the mouse is down in it. What is clicked must be there until it is up. */
let isPressed = false;

/** Whether a list is open. Where the browser does not tell, one with the focus may be. */
const isOpen = (list) => !CSS.supports("selector(:open)") || list.matches(":open");

/** Shows the form with what is known now, but not under a list that is open, or while something is typed or clicked. */
function refreshForm() {
  const typing = document.activeElement;
  const isBusy = (typing?.tagName === "SELECT" && isOpen(typing)) || (typing?.applied !== undefined && typing.value !== typing.applied);
  isStale = isPressed || (isBusy && $("form").contains(typing));
  if (draft && !isStale) showForm();
}

const refreshSoon = () => setTimeout(() => isStale && refreshForm());
// Escape closes a list.
$("form").addEventListener("keyup", refreshSoon);
$("form").addEventListener("pointerdown", () => (isPressed = true));
for (const name of ["pointerup", "pointercancel"]) {
  addEventListener(name, () => {
    isPressed = false;
    refreshSoon();
  }, true);
}
$("form").addEventListener("focusout", ({ target }) => {
  // A browser tells of no change in a control that was made anew while it was typed in.
  if (!isShowing && target.isConnected && target.applied !== undefined && target.value !== target.applied) target.dispatchEvent(new Event("change"));
  refreshSoon();
});

async function findSamples() {
  const found = await ask("samples").catch(() => samples);
  if (!model.isFlow() || same(found, samples)) return;
  samples = found;
  refreshForm();
}

// Picking.

/** The extract steps that picking made. More fields are added to them, rather than a step for each. */
const extracts = new Set();

function showPick(about) {
  if (!site.about) run.view("picked");
  const panel = site.about ? site.beside.open(about.box) : $("pick-panel");
  showPicked(panel, about, {
    taken: () => new Set(Object.keys(draft.output ?? {})),
    inputs: () => new Set(Object.keys(draft.inputs ?? {})),
    outline: (selector) => run.matches(selector),
    async add(...added) {
      const { said, isDone } = await addPicked(...added);
      // Unless something else was picked meanwhile.
      if (isDone && panel.contains(shown)) site.beside.done();
      // What was picked may be closed by now, and nothing else would tell.
      else if (!isDone && (!panel.contains(shown) || panel.closest("[hidden]"))) complain(said);
      return said;
    },
    isInLoop: () => placeOf().isInLoop,
    isWanted() {
      const step = selectedRow()?.step;
      const def = step && model.definition(step);
      const key = ["at", "next"].find((key) => def?.keys.some(({ name }) => name === key));
      const { place } = run.now;
      if (place?.error && place.step === step?.id) return Boolean(key ?? step.fields?.[place.error.facts?.field]);
      if (!key) return false;
      return step[key] === "" || (def.oneOf.includes(key) && def.oneOf.every((name) => step[name] === undefined));
    },
    use(selector) {
      const step = selectedRow()?.step;
      const { place } = run.now;
      const field = place?.error && place.step === step?.id && step.do === "extract" ? step.fields[place.error.facts?.field] : undefined;
      if (field) {
        const name = place.error.facts.field;
        field.at = selector;
        changed(undefined, true);
        return `It is the selector of ${name} in ${step.id} now`;
      }
      const key = step && ["at", "next"].find((key) => model.definition(step)?.keys.some(({ name }) => name === key));
      if (!key) return "The selected step has no selector of its own";
      step[key] = selector;
      changed(undefined, true);
      return `It is the selector of ${step.id} now`;
    },
  });
  const shown = panel.firstElementChild;
  if (!site.about) return;
  site.beside.place();
  panel.querySelector("button")?.focus({ preventScroll: true });
}

/** Where new steps go: at which row, whether after it, and whether the run goes on after them. */
function placeOf() {
  const { place } = run.now;
  const all = model.rows(draft);
  const at = place && place.reason !== "end" && all.find((row) => row.step?.id === place.step);
  const isIn = (row) => Boolean(row) && (["each", "each_option"].includes(row.step?.do) || isIn(row.holder));
  if (at && place.reason === "inside") {
    // After those that were added there before.
    const list = model.listsOf(at.step)[place.list];
    const keys = [...at.keys, at.index, ...list.keys];
    const last = model.listAt(draft, keys).length - 1;
    return { row: { keys, index: Math.max(last, 0), step: model.listAt(draft, keys)[last] }, isAfter: true, isInLoop: isIn(at) };
  }
  if (at) return { row: at, isAfter: false, isInLoop: isIn(at.holder) };
  return { row: all.filter((row) => row.depth === 0).at(-1), isAfter: true, isInLoop: false };
}

/** Adds a step where the run is, and runs it if `isRun`. Says how that went, and whether it is done. */
async function addPicked({ step, output, trial = step, isEntered, input }, isRun) {
  const { place } = run.now;
  const { row, isAfter } = placeOf();
  part = "step";
  const before = row.step && model.stepBefore(draft, row, isAfter);
  if (output) Object.assign((draft.output ??= {}), output);
  if (input) (draft.inputs ??= {})[input] = { type: "file" };
  if (step.do === "extract" && before && extracts.has(before.id) && before.do === "extract") {
    Object.assign(before.fields, step.fields);
    choose(before.id);
  } else {
    choose(model.insertAt(draft, row, step, isAfter));
    if (step.do === "extract") extracts.add(selected);
  }
  const { id } = selectedRow().step;
  // The rows of a list are wanted from every page, not only from the first.
  const isList = (one) => one?.do === "each" && model.allSteps([one]).some((inner) => inner.do === "emit");
  // The run may be paused before the list too.
  const listed = step.do === "paginate" ? [before, isAfter ? undefined : row.step].find(isList) : undefined;
  if (listed) model.moveIn(draft, [{ ...row, index: model.listAt(draft, row.keys).indexOf(listed), step: listed }], id);
  changed(undefined, true);
  if (listed) return { said: `Put ${listed.id} into ${id}, so that it runs on every page. Run the bot again to get all rows. "max" says of how many pages at most`, isDone: true };
  // A run under way has no value for it.
  if (input) return { said: `Added ${id}. Give the path of ${input} under Values, and run the bot again` };
  if (!isRun) return { said: `Added ${id}${isAfter ? "" : ". This run goes on after it"}`, isDone: true };
  if (!place) return { said: `Added ${id}. It was not run, since the run is not paused` };
  await ready();
  if (isEntered) {
    run.enter(id);
    return { said: `Added ${id}. The bot runs again to get there. Turn on Pick when it is paused inside ${id}` };
  }
  try {
    const done = await ask("command", { name: "run", params: { step: trial } });
    if (!done.error && isAfter) await ask("command", { name: "passed", params: { id } });
    run.showHere();
    return done.error ? { said: `Added ${id}, but it failed: ${done.error.message}` } : { said: `Added ${id}, and it worked${step.do === "paginate" ? ". It has no steps yet: put those into it that are for every page" : ""}`, isDone: true };
  } catch (error) {
    const { stale } = run.now;
    return { said: stale ? `Added ${id}. It was not run, since ${stale}: run the bot again to get here` : `Added ${id}, but it could not run: ${error.message}` };
  }
}

/** Applies what is being typed, and waits until rado has it. */
async function ready() {
  const typing = document.activeElement;
  if (typing?.applied !== undefined && typing.value !== typing.applied) typing.dispatchEvent(new Event("change"));
  while (isSending) await new Promise((go) => setTimeout(go, 5));
}

$("outside").querySelector("button").addEventListener("click", () => save(true));

// Showing.

const sections = [
  { section: "Inputs", key: "/inputs", path: "inputs", keys: ["inputs"] },
  { section: "Output", key: "/output", path: "output", keys: ["output"] },
  { section: "Settings", key: "/settings", path: "settings", keys: ["name", "settings"] },
].map((row) => ({ depth: 0, word: "", ...row }));

const rows = () => model.rows(draft);
const selectedRow = () => rows().find((row) => row.key === selected);
/** What the form is of. */
const shownRow = () => sections.find((row) => row.key === part) ?? selectedRow();

$("forms").addEventListener("click", ({ target }) => target.dataset.form && showPart(target.dataset.form));
walkTabs($("forms"), (tab) => showPart(tab.dataset.form));

function showPart(name) {
  if (name === part) return;
  part = name;
  showTree();
  showForm();
}

/** Selects a step, and maybe more beside it. */
function choose(key, more = []) {
  selected = key;
  others = new Set(more);
  others.delete(key);
  from = key;
}

const isChosen = (row) => row.key === selected || (others.has(row.key) && row.step !== undefined);

/** The rows of the selected steps in their order, without those in another one. */
function chosenRows() {
  const isInChosen = (row) => row !== undefined && (isChosen(row) || isInChosen(row.holder));
  return rows().filter((row) => row.step && isChosen(row) && !isInChosen(row.holder));
}

/** Selects all steps from the one that was selected last to this one. */
function extend(key) {
  const start = from;
  const shown = tree.shown;
  const [a, b] = [start, key].map((key) => shown.findIndex((row) => row.key === key));
  if (a < 0 || !shown[b].step) return choose(key);
  choose(key, shown.slice(Math.min(a, b), Math.max(a, b) + 1).filter((row) => row.step).map((row) => row.key));
  from = start;
}

/** Selects one more step, or one less. */
function add(key) {
  const all = rows();
  const row = all.find((row) => row.key === key);
  const rest = all.filter((other) => other.step && other !== row && isChosen(other)).map(({ key }) => key);
  if (!row.step || !selectedRow().step) choose(key);
  else if (!isChosen(row)) choose(key, rest);
  else if (rest.length) choose(key === selected ? rest.at(-1) : selected, rest);
}

/** The rows that are dragged with one. */
const moved = (row) => (isChosen(row) ? chosenRows() : [row]);

/** Moves steps that were dragged. */
function move(row, to, isAfter) {
  const before = JSON.stringify(draft);
  if (!isChosen(row)) choose(row.key);
  model.moveTo(draft, moved(row), to, isAfter);
  part = "step";
  if (JSON.stringify(draft) !== before) changed(undefined, true);
  tree.focus();
}

/** The same for what is done in the tree, which keeps the keyboard. */
function chooseHere(change) {
  selectMore(change);
  tree.focus();
}

const graph = new Graph({ add: (row, isAfter) => pick({ row, isAfter }), moved, move, select: (id) => select(id) });
const drag = new ListDrag({ isOn: () => !graph.isOn, moved, move });
const tree = new Tree($("tree"), {
  graph,
  drag,
  select(key) {
    select(key);
    tree.focus();
  },
  extend: (key) => chooseHere(() => extend(key)),
  add: (key) => chooseHere(() => add(key)),
  toggle: (id) => run.toggle(id),
  menu: (x, y) => menu.open(x, y),
  keys: {
    Enter: () => focusForm(),
    F2: () => focusForm(),
    Insert: () => act("add"),
    "+": () => act("add"),
    b: () => act("break"),
    Delete: () => act("remove"),
    "Ctrl+d": () => act("duplicate"),
    "Ctrl+c": () => act("copy"),
    "Ctrl+x": () => act("cut"),
    "Ctrl+a": () => chooseHere(() => choose(selected, tree.shown.filter((row) => row.step).map((row) => row.key))),
    Escape: () => chooseHere(() => choose(selected)),
    "Alt+ArrowUp": () => act("up"),
    "Alt+ArrowDown": () => act("down"),
    "Alt+ArrowRight": () => act("in"),
    "Alt+ArrowLeft": () => act("out"),
  },
});

const menu = new Menu({
  act,
  leave: () => tree.focus(),
  prepare(menu) {
    const chosen = chosenRows();
    const isSeveral = chosen.length > 1;
    // Without a step, one can only be put there, and an empty branch can go.
    for (const item of menu.querySelectorAll("button")) item.disabled = !chosen.length && !["add", "paste", "remove"].includes(item.dataset.act);
    const name = (act, text) => (menu.querySelector(`[data-act=${act}] > span`).textContent = text);
    for (const [act, does] of [["cut", "Cut"], ["copy", "Copy"], ["duplicate", "Duplicate"], ["remove", "Delete"]]) {
      name(act, model.say(isSeveral ? `${does} ${chosen.length} steps` : does));
    }
    const it = isSeveral ? "them" : "it";
    name("add", model.say(`Add a step after ${it}`));
    name("paste", `Paste after ${it}`);
    name("break", areBreaks(chosen) ? `Do not pause before ${it}` : `Pause before ${it}`);
    if (isSeveral) menu.querySelector("[data-act=here]").disabled = true;
    if (isSeveral && !model.areTogether(chosen)) for (const act of ["up", "down", "in", "out"]) menu.querySelector(`[data-act=${act}]`).disabled = true;
    menu.querySelector("[data-act=open]").disabled = isSeveral || !chosen[0]?.step.bot;
    if (!run.canRunTo()) menu.querySelector("[data-act=here]").disabled = true;
  },
});

/** Whether the run pauses before all of these steps. */
const areBreaks = (chosen) => chosen.length > 0 && chosen.every(({ step }) => run.breakpoints.some(({ id }) => id === step.id));

/** Whether the person chose the graph last. */
let wantsGraph = false;

function showAsGraph(isOn) {
  graph.turn(isOn);
  $("as-graph").setAttribute("aria-pressed", isOn);
}

$("as-graph").addEventListener("click", () => {
  wantsGraph = !graph.isOn;
  showAsGraph(wantsGraph);
  // Each editor has a port of its own, and of what a browser keeps, only cookies do not mind.
  document.cookie = `rado-view=${graph.isOn ? "graph" : "list"}; max-age=31536000; samesite=strict`;
  showTree();
});
if (/(^|; )rado-view=graph(;|$)/.test(document.cookie)) showAsGraph((wantsGraph = true));

const past = new Past({
  ask,
  complain,
  select: (id) => rows().some((row) => row.key === id) && select(id),
  showRows: (id, all) => run.showRows(id, all),
  showDid: (id, name, did) => run.showDid(id, name, did),
  going: () => (run.isGoing() ? run.now.id : undefined),
});

const run = new Run({
  past,
  ask,
  complain,
  ready,
  tree,
  openStep,
  selected: () => selectedRow()?.step,
  typeOf: (id) => rows().find(({ step }) => step?.id === id)?.step.do,
  gives: () => !draft || model.allSteps(model.stepsOf(draft)).some((step) => step.do === "emit"),
  wrong: () => problems.length && "Something is wrong with the flow, so it cannot run yet. See the problems of its stages.",
  select: (id) => rows().some((row) => row.key === id) && select(id),
});

const site = new Site({ ask, tell, send, complain, leave: () => document.querySelector("#tree [tabindex='0']")?.focus() });

function show() {
  $("name").textContent = draft.name;
  document.title = `${draft.name} - rado`;
  if (!selectedRow()) choose(rows()[0].key);
  showTree();
  showForm();
}

function select(key) {
  if (key === selected && part === "step" && !others.size) return followStage();
  selectMore(() => choose(key));
  followStage();
}

/** Shows the rows after the selected stage, if the flow ran (EDT-23). */
function followStage() {
  if (model.isFlow()) run.follows(selectedRow()?.step?.id, run.now.state !== "none" || Object.keys(samples).length > 0);
}

/** Shows what `change` selects. */
function selectMore(change) {
  const before = [selected, part].join();
  change();
  part = "step";
  showTree();
  // What is being typed there is left alone.
  if ([selected, part].join() !== before) showForm();
}

/** The rows that a problem is in: the innermost, and those around it. */
function rowOf(path) {
  const section = sections.find(({ keys }) => keys.some((key) => model.isIn(path, key)));
  return section ?? rows().filter((row) => model.isIn(path, row.path)).at(-1);
}

function showTree() {
  if (model.isFlow()) run.follows(selectedRow()?.step?.id, false);
  // Finding the row takes a while, so once for each.
  showHistory();
  run.sayEmpty();
  const typed = unreadNow();
  const all = [...problems, ...typed, ...warnings.map((warning) => ({ ...warning, kind: "warning" }))].map((problem) => ({ ...problem, row: rowOf(problem.path) }));
  const wrong = new Set();
  const warned = new Map();
  for (const { row, kind, message } of all) {
    if (kind === "warning") row && warned.set(row.key, message);
    else for (let around = row; around; around = around.holder) wrong.add(around.key);
  }
  const shown = rows();
  const chosen = shown.filter(isChosen).map((row) => row.key);
  tree.show(shown, selected, wrong, warned, new Set(chosen));
  showFailed();
  $("several").hidden = chosen.length < 2 || part !== "step";
  $("several").textContent = `${chosen.length} ${model.say("steps")} are selected. This is the form of ${selected}.`;
  chooseTab($("forms"), (tab) => tab.dataset.form === part);
  for (const tab of $("forms").children) tab.classList.toggle("wrong", wrong.has(tab.dataset.form));
  // A flow in its file can stop fitting its bots.
  const isWritten = model.isFlow() && model.stepsOf(draft).length > 0 && same(draft, base) && !typed.length;
  const count = problems.length + typed.length;
  $("saved").textContent = count ? `${isWritten ? "" : "Not saved: "}${count} problem${count === 1 ? "" : "s"}` : "Saved";
  $("problems").replaceChildren(...all.map(({ path, message, suggestion, kind, row, isStep }) => {
    const text = `${message}${suggestion ? `; did you mean ${suggestion}?` : ""}`;
    const go = () => {
      if (row?.section) showPart(row.key);
      else if (row) select(row.key);
      if (isStep && !$("as-json").checked) {
        $("as-json").checked = true;
        showForm();
      }
      focusPath(path);
    };
    const isLost = kind === "warning" && row?.step && message.endsWith('no "emit" outputs the row after that');
    return make("li", {},
      make("button", { type: "button", class: kind, onclick: go }, `${row?.step?.id ?? row?.section ?? model.say("bot")}: ${text}`),
      isLost ? make("button", { type: "button", class: "mend", onclick: () => addEmit(row) }, "Add emit") : undefined);
  }));
}

/** Gives out the row that a step fills: at the end of the loop that each row is of, or else of the bot. */
function addEmit(row) {
  let last = row;
  // The items of `into` are part of a row, and not one.
  const isRound = ({ step }) => step.do === "paginate" || (["each", "while", "each_option"].includes(step.do) && step.into === undefined);
  while (last.holder && !isRound(last.holder)) last = last.holder;
  const beside = rows().filter(({ step, keys }) => step && String(keys) === String(last.keys));
  part = "step";
  choose(model.insertAt(draft, beside.at(-1), model.newStep(draft, "emit"), true));
  changed(undefined, true);
  tree.focus();
}

/** Whether controls are being replaced. One that loses the focus by that has nothing to apply. */
let isShowing = false;

/** Where the step whose form is shown was then. */
let shownPath = "";
/** The key of what the form is of. */
let shownKey = null;
/** What was selected when the form was shown, to go back to when a change is undone. */
let [wasSelected, wasPart] = [null, "step"];

function showForm() {
  const { id = "", value, applied: before, selectionStart, selectionEnd } = document.activeElement ?? {};
  const row = shownRow();
  // Not every list has an id.
  const alike = () => [...$("form").querySelectorAll("select")].filter((list) => list.getAttribute("aria-label") === label);
  const label = document.activeElement?.getAttribute("aria-label");
  const place = id ? -1 : alike().indexOf(document.activeElement);
  // Steps before it may be new or gone.
  const now = id.replace(`:${shownPath}`, () => `:${row.path}`);
  shownPath = row.path;
  // All steps have the same field for their JSON.
  const isOther = id === "json" && shownKey !== row.key;
  shownKey = row.key;
  isStale = false;
  [wasSelected, wasPart] = [selected, part];
  $("json-switch").hidden = !row.step;
  isShowing = true;
  $("form").replaceChildren(...formOf(row));
  isShowing = false;
  const again = place < 0 ? now && $("form").contains($(now)) && $(now) : alike()[place];
  if (again) {
    unfold(again);
    again.focus();
    // What was typed and not applied yet stays.
    if (before !== undefined && value !== before && !isOther) again.value = value;
    if (typeof selectionStart === "number" && typeof again.selectionStart === "number") again.setSelectionRange(selectionStart, selectionEnd);
  }
  mark();
}

// Where the form was shown anew under what is typed, the browser knows of no change at Enter.
$("form").addEventListener("keydown", ({ key, target }) => {
  if (key !== "Enter" || target.tagName !== "INPUT" || target.applied === undefined) return;
  setTimeout(() => target.isConnected && target.value !== target.applied && target.dispatchEvent(new Event("change")));
});

function formOf(row) {
  const at = {
    path: row.step ? row.path : "",
    // Its place in the step, which stays the same when steps before it come or go.
    within: (path) => `${row.key} ${row.step ? path.slice(row.path.length) : path}`,
    complain,
    unread: {
      textAt: (path) => unreadNow() && unreadAt(row, restOf(row, path))?.text,
      keep: (path, text, message) => setUnread(row, restOf(row, path), text, message),
      forget: (path) => setUnread(row, restOf(row, path)),
    },
    focus: focusPath,
    renamed,
    // Of what a step fills, and of the output.
    ...(model.isFlow() ? ofStage(row) : { known: (path) => (row.step && path === model.pathTo(row.path, "fields") ? Object.keys(model.fieldsOf(draft, listsAround(row)) ?? {}) : undefined) }),
    filledBy,
    changed: (anew) => isShowing || changed(row, anew),
  };
  if (row.section) {
    const keys = format().filter((key) => row.keys.includes(key.name));
    const form = forms.object({ name: "Bot", keys }, draft, at);
    return model.isFlow() && row.key === "/output" ? [followed(), ...form] : form;
  }
  if (!row.step) return [make("h2", {}, model.say("No steps")), make("p", {}, model.isFlow() ? "Say where the rows come from." : "Drag steps here, or add one."), make("button", { type: "button", onclick: () => pick() }, model.say("Add a step"))];
  const def = model.definition(row.step);
  const isJson = $("as-json").checked;
  const title = [icon(row.step.do), model.isFlow() ? titleOf(row.step.do) : make("code", {}, row.step.do)];
  if (isJson || !def) return [make("h2", {}, ...title), jsonForm(row)];
  return [forms.stepTitle(row.step, at, ...title), make("p", { class: "help" }, def.help), ...forms.stepForm(row.step, def, at)];
}

const botOf = (step) => bots.find(({ bot }) => bot === step?.bot);

/** What can be chosen in the form of a stage, or in the output of a flow. */
function ofStage(row) {
  if (!row.step) {
    const known = (path) => (path === "output" ? Object.keys(fieldsAtEnd(draft)) : undefined);
    return { known: Object.assign(known, { text: "Add a field of the last stage", value: (_, name) => model.clone(fieldsAtEnd(draft)[name]) }) };
  }
  const { step, path: at } = row;
  const before = stageBefore(row);
  const other = step.do === "join" ? step.stages?.at(-1) : undefined;
  const bot = step.do === "bot" ? botOf(step) : undefined;
  const choices = new Choices(step, at, {
    before: fieldsBefore(row),
    seen: samples[before?.id],
    there: other ? gives[other.id] : bot?.fields,
    seenThere: samples[other?.id],
    inputs: draft.inputs,
    wanted: bot?.inputs ?? undefined,
  });
  const known = (path) => (step.do === "set" && path === model.pathTo(at, "fields") ? Object.keys(fieldsBefore(row)) : undefined);
  const own = (here, value) => {
    if (step.do === "bot" && here.path === model.pathTo(at, "bot")) return botChooser(row, value);
    if (bot && here.path === model.pathTo(at, "with")) {
      return inputsOf(value, bot.inputs ?? {}, here, (value, here, name, none) =>
        valueOf(here, value, choices.sources(here.path), { name, none, typedInput: () => forms.dataInput(value, here, name) }));
    }
    if (step.do === "read" && here.path === model.pathTo(at, "file")) return fileChooser(here, value, choices);
    return undefined;
  };
  return { choices, own, known: Object.assign(known, { text: "Change a field", value: (_, name) => `\${row.${name}}` }) };
}

/** Lets a person choose the input that names a file, or make one. */
function fileChooser(here, value, choices) {
  const add = () => {
    let name = "file";
    for (let n = 2; draft.inputs?.[name]; n++) name = `file${n}`;
    (draft.inputs ??= {})[name] = { type: "file" };
    here.set(`\${input.${name}}`, true);
  };
  const button = make("button", { type: "button", onclick: add }, "New input for a file");
  return make("div", { class: "items" }, valueOf(here, value, choices.sources(here.path), { name: "file" }), button);
}

/** Says whether the output follows the last stage, and lets it. */
function followed() {
  const end = fieldsAtEnd(draft);
  if (same(draft.output ?? {}, end)) return make("p", { class: "help", id: "follows" }, "These are all fields of the last stage. They follow it until you change them.");
  const take = () => {
    draft.output = model.clone(end);
    changed(undefined, true);
  };
  return make("div", { class: "line", id: "follows" }, make("button", { type: "button", onclick: take }, "Take all fields of the last stage"));
}

/** The stage whose bot was just chosen. What comes to it may be known only once the flow was checked. */
let toGive = null;

/** Gives the inputs of a stage's bot that have nothing yet what has their name and type. Returns whether there was some. */
function giveInputs(row) {
  const { step } = row;
  const given = Object.entries(givenBy(botOf(step)?.inputs, fieldsBefore(row), draft.inputs)).filter(([name]) => !Object.hasOwn(step.with ?? {}, name));
  if (given.length) step.with = { ...step.with, ...Object.fromEntries(given) };
  return given.length > 0;
}

/** Lets a person choose the bot of a stage, make a new one, or open it (EDT-20). */
function botChooser(row, value) {
  const about = bots.find(({ bot }) => bot === value);
  const named = ({ bot, fields }) => `${bot}${Object.keys(fields ?? {}).length ? ` (${Object.keys(fields).join(", ")})` : ""}`;
  const options = bots.map((one) => make("option", { value: one.bot }, named(one)));
  if (!about) options.unshift(make("option", { value: value ?? "" }, value ? `${value} (no valid bot)` : "Choose a bot"));
  const select = make("select", { id: `in:${row.path}.bot`, "aria-label": "bot" }, ...options);
  select.value = value ?? "";
  select.addEventListener("change", () => {
    if (select.value === (value ?? "")) return;
    const { step } = row;
    step.bot = select.value;
    // What the bot before took and gave is not for this one, but for what both have.
    const wanted = botOf(step)?.inputs ?? {};
    step.with = Object.fromEntries(Object.entries(step.with ?? {}).filter(([name]) => Object.hasOwn(wanted, name)));
    if (!Object.keys(step.with).length) delete step.with;
    delete step.fields;
    giveInputs(row);
    toGive = step.id;
    changed(row, true);
  });
  const open = make("button", { type: "button", onclick: () => openBot() }, "Open the bot");
  open.disabled = !about;
  return make("div", { class: "items" }, select, make("div", { class: "line" }, open, make("button", { type: "button", onclick: () => askForBot(row) }, "New bot")));
}

/** Asks which bots there are now, and shows them. */
async function findBots() {
  const found = await ask("bots").catch(() => bots);
  if (same(found, bots) || !model.isFlow()) return;
  bots = found;
  if (draft && shownRow()?.step?.do === "bot") refreshForm();
}

window.addEventListener("focus", () => model.isFlow() && findBots());

/** The step to select in the bot that opens next, and whether it is to run to where that failed. */
let toStep = null;

/** Opens the bot of a stage here, instead of the flow: `to` a step, and with what it got for a row or in a run, if there are any. */
async function openBot(stage = selectedRow()?.step, to = null, { row, run } = {}) {
  await ready();
  if (!model.isFlow() || stage?.do !== "bot" || !stage.bot) return;
  toStep = to;
  try {
    await ask("openBot", { flow: draft, stage: stage.id, bot: stage.bot, row, run });
    complain("");
  } catch (error) {
    toStep = null;
    complain(error.message);
  }
}

/** Selects the step that the bot was opened for. Returns it if the bot is to run to where it failed. */
function goToStep() {
  if (toStep === null || model.isFlow()) return undefined;
  const to = toStep;
  toStep = null;
  if (rows().some(({ key }) => key === to.step)) {
    select(to.step);
    return to.isFailed ? to : undefined;
  }
  complain(`The bot has no step ${to.step} any more`);
  return undefined;
}

/** The errors that are shown, as a text. */
let shownFailed = "";

/** Shows the errors that the selected stage had in the last run (EDT-24). */
function showFailed() {
  const stage = model.isFlow() && draft && part === "step" ? selectedRow()?.step : undefined;
  const did = stage && Object.hasOwn(run.last.steps, stage.id) ? run.last.steps[stage.id] : undefined;
  const errors = did?.errors ?? [];
  const text = JSON.stringify([stage?.id, errors, did?.absorbed]);
  // What is there already stays, as somebody may be about to click it.
  if (text === shownFailed) return;
  shownFailed = text;
  $("failed").hidden = !errors.length;
  $("failed").replaceChildren(
    make("p", {}, "Errors of the last run"),
    make("ul", {}, ...errors.map((error) => {
      const { position, message, facts = {} } = error;
      const where = position ? placeIn(error) : "";
      const said = make("span", {}, where ? `${where[0].toUpperCase()}${where.slice(1)}: ${message}` : message);
      if (!facts.run || !facts.botStep) return make("li", {}, said);
      const open = () => {
        const now = selectedRow()?.step;
        if (now?.bot !== facts.bot) return complain(`${now?.id} has another bot now`);
        return openBot(now, { step: facts.botStep, at: facts.botPosition, isFailed: true }, { run: facts.run });
      };
      return make("li", {}, said, " ", make("button", { type: "button", "aria-label": `Open the bot there${where && `, ${where}`}`, onclick: open }, "Open the bot there"));
    })),
    ...(errors.length >= 20 ? [make("p", { class: "help" }, "There may be more. See the log.")] : []),
  );
}

/** Opens the bot of a stage where it read a value. */
function openStep(id, step, row) {
  const stage = rows().find(({ key }) => key === id)?.step;
  if (stage?.do !== "bot") return complain(`The flow has no bot at ${id} any more`);
  return openBot(stage, { step }, { row: row ?? undefined });
}

const stageBefore = ({ keys, index }) => (index ? model.listAt(draft, keys)[index - 1] : undefined);

/** The fields that rows have before a stage. */
const fieldsBefore = (row) => gives[stageBefore(row)?.id] ?? {};

/** Asks what a new bot is for. The first stage has one address, and later ones often another for each row. */
function askForBot(row) {
  const { name, url, from } = $("new-bot").querySelector("form").elements;
  const fields = Object.entries(fieldsBefore(row)).filter(([, { type }]) => type === "url" || type === "string").map(([name]) => name);
  from.replaceChildren(make("option", { value: "" }, "Always the same address"), ...fields.map((field) => make("option", { value: field }, `The address in ${field} of each row`)));
  from.value = fields.find((field) => /url|link|href/i.test(field)) ?? "";
  from.parentElement.hidden = !fields.length;
  [name.value, url.value] = ["", ""];
  from.dispatchEvent(new Event("change"));
  $("new-bot").querySelector("[role=alert]").textContent = "";
  $("new-bot").showModal();
  name.focus();
}

$("new-bot").querySelector("[name=from]").addEventListener("change", ({ target }) => {
  const { url } = target.form.elements;
  url.disabled = url.parentElement.hidden = target.value !== "";
});
$("new-bot-cancel").addEventListener("click", () => $("new-bot").close());
$("new-bot").querySelector("form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const row = selectedRow();
  const { name, url, from } = event.target.elements;
  try {
    const made = await ask("newBot", { name: name.value, url: url.value, from: from.value });
    $("new-bot").close();
    row.step.bot = made.bot;
    // What the bot before got is not for this one.
    delete row.step.with;
    delete row.step.fields;
    if (Object.keys(made.with).length) row.step.with = made.with;
    changed(undefined, true);
    await openBot();
  } catch (error) {
    $("new-bot").querySelector("[role=alert]").textContent = error.message;
  }
});

$("back").addEventListener("click", async () => {
  await ready();
  ask("back").catch((error) => complain(error.message));
});
$("from").lastElementChild.addEventListener("change", ({ target }) =>
  ask("row", { row: Number(target.value) }).catch((error) => complain(error.message)));
$("tree").addEventListener("dblclick", ({ target }) => target.closest("[role=treeitem]") && openBot());

/** The list fields that the row of a step is in. */
const listsAround = ({ holder }) => (holder ? [...listsAround(holder), ...(holder.step?.into ? [holder.step.into] : [])] : []);

/** The lists around an output field with this path, or nothing if it is something else. */
function listsOfField(path) {
  const lists = path.match(/^output((?:\.[^.[]+\.items\.fields)*)(?:\.[^.[]+|\[.+\])$/)?.[1];
  return lists?.split(".items.fields").map((name) => name.slice(1)).filter(Boolean);
}

/** Says which steps fill an output field. */
function filledBy(path, name) {
  const lists = listsOfField(path);
  if (!lists || model.isFlow()) return undefined;
  const ids = [...new Set(model.fills(draft).filter((fill) => fill.name === name && same(fill.lists, lists)).map(({ id }) => id))];
  if (!ids.length) return make("p", { class: "filled" }, "No step fills it");
  const steps = ids.map((id) => make("button", { type: "button", title: `Select ${id}`, onclick: () => select(id) }, id));
  return make("p", { class: "filled" }, "Filled by ", ...steps);
}

const format = () => model.format.bot;

/** A step as JSON, with those in it. */
function jsonForm(row) {
  const text = make("textarea", { id: "json", class: "code", rows: 16, spellcheck: "false", "aria-label": model.say("The step as JSON") });
  const kept = unreadAt(row, "");
  text.value = text.applied = kept?.text ?? JSON.stringify(row.step, null, 2);
  const apply = () => {
    text.applied = text.value;
    let step;
    try {
      step = JSON.parse(text.value);
      if (typeof step !== "object" || step === null || Array.isArray(step)) throw new Error(model.say("a step is an object"));
    } catch (error) {
      return setUnread(row, "", text.value, `${model.say("That is not a step")}: ${error.message}`);
    }
    setUnread(row, "");
    model.listAt(draft, row.keys)[row.index] = step;
    choose(step.id);
    changed(undefined, true);
  };
  // As with other fields, when it is left.
  text.addEventListener("change", apply);
  text.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" || !event.ctrlKey) return;
    event.preventDefault();
    apply();
  });
  const isOld = kept && kept.was !== JSON.stringify(row.step);
  const old = isOld ? make("p", { class: "help" }, model.say("The step was changed since you typed this. Applying it replaces that.")) : undefined;
  return make("div", { "data-path": row.path }, old, text, make("button", { type: "button", onclick: apply }, "Apply"));
}

/** Shows and saves a change. `row` is the one whose form it was made in. */
function changed(row, anew = false) {
  if (row?.step && row.step.id !== row.key) {
    if (model.rows(draft).filter((other) => other.key === row.step.id).length > 1) {
      complain(`There is a ${model.say("step")} ${row.step.id} already`);
      row.step.id = row.key;
      return showForm();
    }
    if (selected === row.key) selected = row.step.id;
    for (const one of unread) if (one.row === row.key) one.row = row.step.id;
    row.key = row.step.id;
  }
  // A field of the output that was dropped there is not declared again.
  if (!row?.section) model.connect(JSON.parse(applied), draft);
  const after = JSON.stringify(draft);
  if (after !== applied) {
    done.push({ before: applied, after, selected: wasSelected, part: wasPart });
    undone = [];
    applied = after;
    // The step may have another id now, and the form is not always shown anew.
    [wasSelected, wasPart] = [selected, part];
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
  const row = shownRow();
  if (row.step && path === model.pathTo(model.pathTo(row.path, "fields"), from)) return model.renameFill(draft, listsAround(row), from, to);
  const lists = listsOfField(path);
  if (lists) model.renameField(draft, lists, from, to);
}

/** Says at the controls what is wrong. */
function mark() {
  for (const said of $("form").querySelectorAll(".wrong-here")) said.remove();
  for (const input of $("form").querySelectorAll("[aria-invalid]")) input.removeAttribute("aria-invalid");
  for (const { path, message, suggestion } of [...problems, ...unreadNow()]) {
    const field = fieldAt(path);
    if (!field) continue;
    unfold(field);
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

/** Opens what a part of the form is folded in. */
function unfold(part) {
  for (let more = part?.closest("details"); more; more = more.parentElement.closest("details")) more.open = true;
}

const shownControls = () => [...$("form").querySelectorAll(controls)].filter((control) => control.checkVisibility());

function focusPath(path, prefix = "in:") {
  const control = $(prefix + path) ?? fieldAt(path)?.querySelector(controls) ?? $("form").querySelector(controls);
  unfold(control);
  control?.focus();
  control?.select?.();
}

function focusForm() {
  shownControls()[0]?.focus();
}

// Doing.

/** What is done to the selected steps where they are. */
const moves = {
  up: (bot, chosen) => model.moveBy(bot, chosen, -1),
  down: (bot, chosen) => model.moveBy(bot, chosen, 1),
  in: model.moveIn,
  out: model.moveOut,
};

function act(name) {
  if (name === "add") return pick();
  if (name === "undo") return goBack(done, undone, true);
  if (name === "redo") return goBack(undone, done, false);
  if (name === "paste") return paste(copied);
  // Flows are not paused (EDT-22).
  if (model.isFlow() && (name === "here" || name === "break")) return;
  if (name === "open") return openBot();
  if (name === "here") return run.toSelected();
  const chosen = chosenRows();
  if (name === "break") {
    const isOn = areBreaks(chosen);
    for (const { step } of chosen) if (areBreaks([{ step }]) === isOn) run.toggle(step.id);
    return;
  }
  if (name === "copy" || name === "cut") {
    if (chosen.length) copy(chosen.map(({ step }) => step));
    if (name === "copy" || !chosen.length) return;
    name = "remove";
  }
  const before = JSON.stringify(draft);
  if (name === "remove") choose(chosen.length ? model.remove(draft, chosen) : model.removeList(draft, selectedRow()));
  else if (!chosen.length) return;
  else if (name === "duplicate") chooseAll(model.paste(draft, chosen.at(-1), chosen.map(({ step }) => step)));
  else if (model.areTogether(chosen)) moves[name](draft, chosen);
  if (JSON.stringify(draft) === before) return;
  part = "step";
  changed(undefined, true);
  // Another stage is selected now, if this one was removed.
  followStage();
  tree.focus();
}

/** Selects steps that were just added. The form is that of the last. */
const chooseAll = (keys) => choose(keys.at(-1), keys);

/** The row that something new goes after. */
const lastRow = () => chosenRows().at(-1) ?? selectedRow();

/** What was copied here last, as text. */
let copied = "";

/** Copies steps, also for the editors of other bots. */
function copy(steps) {
  copied = JSON.stringify(steps.length === 1 ? steps[0] : steps, null, 2);
  // Unlike `navigator.clipboard`, this is done at once, before anything can be pasted.
  const put = (event) => {
    event.preventDefault();
    event.clipboardData.setData("text/plain", copied);
  };
  document.addEventListener("copy", put, { capture: true, once: true });
  document.execCommand("copy");
  document.removeEventListener("copy", put, { capture: true });
}

/** Adds steps that were copied after the selected ones. */
function paste(text) {
  const steps = model.stepsIn(text);
  if (!steps) return complain(model.say(text ? "What was copied is not a step" : "Copy or cut a step first"));
  complain("");
  part = "step";
  chooseAll(model.paste(draft, lastRow(), steps));
  changed(undefined, true);
  tree.focus();
}

document.addEventListener("paste", (event) => {
  if (!$("tree").contains(document.activeElement)) return;
  event.preventDefault();
  paste(event.clipboardData.getData("text/plain") || copied);
});

$("toolbar").addEventListener("click", ({ target }) => {
  const name = target.closest("button")?.dataset.act;
  if (name) act(name);
});

/** Asks for the type of a new step. It goes to a place, or else after the selected step. */
function pick(place) {
  const add = (type) => {
    $("types").close();
    const step = model.newStep(draft, type);
    part = "step";
    choose(place ? model.insertAt(draft, place.row, step, place.isAfter) : model.insert(draft, lastRow(), step));
    changed(undefined, true);
    // The id is there already, so the first thing to fill in is after it.
    const fields = shownControls();
    (fields[1] ?? fields[0])?.focus();
  };
  const order = Object.keys(kinds());
  const row = place?.row ?? lastRow();
  // Only some stages make rows, and some only that.
  const isFirst = !row.step || (row.index === 0 && place?.isAfter === false);
  const fits = (def) => !model.isFlow() || (isFirst ? def.canBeFirst : !def.mustBeFirst);
  const types = model.format.steps.filter(fits).toSorted((a, b) => order.indexOf(kindOf(a.name)) - order.indexOf(kindOf(b.name)));
  $("type-list").replaceChildren(...types.map((def) =>
    make("button", { type: "button", onclick: () => add(def.name) }, model.isFlow() ? make("b", { "data-type": def.name }, titleOf(def.name)) : make("code", {}, def.name), icon(def.name), make("span", {}, def.help), make("span", { class: "kind" }, kinds()[kindOf(def.name)].title))));
  $("type-filter").value = "";
  $("types").showModal();
  $("type-filter").focus();
}

const shownTypes = () => [...$("type-list").children].filter((button) => !button.hidden);

$("type-filter").addEventListener("input", () => {
  const words = $("type-filter").value.toLowerCase().split(/\s+/);
  // A stage is also found by the name that it has in the file.
  const textOf = (button) => `${button.firstChild.dataset.type ?? ""} ${button.textContent}`.toLowerCase();
  const matches = (button) => words.every((word) => textOf(button).includes(word));
  for (const button of $("type-list").children) button.hidden = !matches(button);
  // Those whose name starts so come first.
  const [first] = words;
  const starts = (button) => (button.firstChild.dataset.type ?? button.firstChild.textContent).startsWith(first);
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

document.addEventListener("keydown", (event) => {
  const key = event.key.toLowerCase();
  if (!(event.ctrlKey || event.metaKey) || event.altKey || (key !== "z" && key !== "y") || !draft) return;
  // What is being typed is undone by the browser. Only fields that were applied since have something for the bot to undo.
  const typing = document.activeElement;
  const isText = typing?.matches("textarea, input:not([type=checkbox], [type=radio])");
  if (document.querySelector("dialog[open]") || (isText && (typing.id === "json" || typing.applied === undefined || typing.value !== typing.applied))) return;
  event.preventDefault();
  act(key === "y" || event.shiftKey ? "redo" : "undo");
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
for (const kind of $("create").elements.kind) {
  kind.addEventListener("change", () => {
    const isFlow = $("create").elements.kind.value === "flow";
    $("create").elements.url.disabled = isFlow;
    $("create").elements.url.parentElement.hidden = isFlow;
  });
}
$("open-window").addEventListener("click", () => ask("openWindow").catch((error) => complain(error.message)));

connect();

// The look: that of the computer, until the person chooses.

const look = $("look");
const prefersDark = matchMedia("(prefers-color-scheme: dark)");
const isDark = () => (document.documentElement.dataset.look ?? (prefersDark.matches ? "dark" : "light")) === "dark";
const showLook = () => (look.textContent = isDark() ? "Light look" : "Dark look");
const chosenLook = /(?:^|; )rado-look=(light|dark)(?:;|$)/.exec(document.cookie)?.[1];
if (chosenLook) document.documentElement.dataset.look = chosenLook;
prefersDark.addEventListener("change", showLook);
look.addEventListener("click", () => {
  document.documentElement.dataset.look = isDark() ? "light" : "dark";
  document.cookie = `rado-look=${document.documentElement.dataset.look}; max-age=31536000; samesite=strict`;
  showLook();
});
showLook();
