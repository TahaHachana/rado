// What was picked in Chrome, and what can be done with it (EDT-4, EDT-6).

import { make } from "./make.js";

/** A name for a field, from what a page calls an element. */
export function nameOf(about, taken) {
  const words = [...about.names, about.text].map((name) => name.trim()).find((name) => /[a-z]/i.test(name) && name.length <= 40) ?? about.kind;
  const parts = words.normalize("NFKD").replace(/[^A-Za-z0-9]+/g, " ").trim().split(" ").slice(0, 4).map((part) => (/^[A-Z][A-Z0-9]+$/.test(part) ? part[0] + part.slice(1).toLowerCase() : part));
  const camel = parts.map((part, i) => (i ? part[0].toUpperCase() + part.slice(1) : part[0].toLowerCase() + part.slice(1))).join("");
  const base = /^[a-z]/.test(camel) ? camel : `field${camel}`;
  let name = base;
  for (let n = 2; taken.has(name); n++) name = `${base}${n}`;
  return name;
}

const isButton = /^(button|submit|reset|image|file|hidden|checkbox|radio)$/;

/** Whether a text is little more than a number, such as `Price: 49.00 EUR`. One in a name or a sentence is not what is wanted of it. */
const isMostlyNumber = (text) => !/\p{L}{4}/u.test(text.replace(/^[^:]*:/, ""));

/** How many a list has, in words for people who do not know HTML. */
const countOf = ({ count, tag }) => `${count} ${tag === "tr" ? "rows" : "items"}`;

/** How a value is read from it, the likely way first: what people call that, `get`, and the type of the field. */
function readings({ tag, kind, options, number, text: read, shown }) {
  const text = { of: "text", type: "string" };
  if (kind === "link") return [text, { of: "address", get: "attr:href", type: "url" }];
  if (tag === "img") return [{ of: "address", get: "attr:src", type: "url" }];
  if (options || tag === "textarea" || (tag === "input" && !isButton.test(kind))) return [{ of: "value", get: "value", type: "string" }];
  if (!number) return [text];
  const asNumber = { of: "number", ...number };
  return isMostlyNumber(shown || read) ? [asNumber, text] : [text, asNumber];
}

/**
 * The steps that fit what was picked, the likely ones first: `{ title, step, output, trial, isEntered, isSeldom }`. `trial` is what is run at once, if that is
 * another step; `isEntered` says to go into it instead. `input` is a file that it needs from the person. `value` is what
 * the person typed for a field, and `inputs` are the names of inputs that there are.
 */
export function stepsFor(about, at, value, taken, inputs) {
  const { tag, kind, options, checked, lists } = about;
  const name = nameOf(about, taken);
  const read = (from, { get, clean }) => ({ ...(from !== ":self" && { at: from }), ...(get && { get }), ...(clean && { clean }) });
  const steps = readings(about).map((reading) => ({
    title: `Extract its ${reading.of}`,
    step: { do: "extract", fields: { [name]: read(at, reading) } },
    output: { [name]: { type: reading.type } },
  }));
  const save = (at) => ({ do: "download", at, to: `row.${name}` });
  const file = { [name]: { type: "file" } };
  if (tag === "img") steps.unshift({ title: "Save the picture", step: save(at), output: file });
  if (about.isFile) steps.unshift({ title: "Save the file", step: save(at), output: file });
  if (tag === "input" && kind === "file") {
    const input = nameOf(about, inputs);
    steps.unshift({ title: "Upload a file", step: { do: "upload", at, files: `\${input.${input}}` }, input });
  }
  if (options) {
    steps.unshift(
      { title: "Choose", step: { do: "select", at, option: value } },
      { title: "Go through its options", step: { do: "each_option", at, steps: [] }, isEntered: true },
    );
  } else if (checked !== undefined) steps.unshift({ title: checked ? "Untick" : "Tick", step: { do: "check", at, ...(checked && { checked: false }) } });
  else if (tag === "textarea" || (tag === "input" && !isButton.test(kind))) steps.unshift({ title: "Fill", step: { do: "fill", at, value } });
  const click = { title: "Click", step: { do: "click", at } };
  if (kind === "button") steps.unshift(click);
  else steps.push(click);
  for (const list of lists) {
    const [reading] = readings(about);
    // It gives no rows by itself, so it is only for a list that cannot be extracted.
    if (!list.fields.length) {
      const step = { do: "each", at: list.selector, steps: [{ do: "extract", fields: { [name]: read(list.inner, reading) } }] };
      steps.push({ title: `Loop over the ${countOf(list)}`, step, output: { [name]: { type: reading.type } }, trial: { ...step, max: 3 } });
    }
    if (tag === "img" || about.isFile) {
      const step = { do: "each", at: list.selector, steps: [save(list.inner), { do: "emit" }] };
      steps.push({ title: `Save the ${tag === "img" ? "picture" : "file"} of each of the ${countOf(list)}`, step, output: file, trial: { ...step, max: 3 } });
    }
  }
  // A file has no page.
  if (kind === "link") steps.splice(about.isFile ? 1 : 0, 0, { title: "Go to its page", step: { do: "visit", at, steps: [] }, isEntered: true });
  if (kind === "link" || kind === "button") {
    const step = { do: "paginate", next: at, steps: [] };
    const paginate = { title: "Go through the pages with it", step, trial: { ...step, max: 2 } };
    if (about.isNext) steps.unshift(paginate);
    else steps.push({ ...paginate, isSeldom: true });
  }
  steps.push({ title: "Remove it from the page", step: { do: "remove", at }, isSeldom: true });
  return steps;
}

/**
 * Shows what was picked in `panel`. `add` adds a step, and runs it if its second argument says so; `use` puts a selector in the
 * selected step, and `isWanted` says whether that waits for one; `isInLoop` says whether a new step would be in one; `outline` shows a selector in the page and says what it matches.
 */
export function showPicked(panel, about, { taken, inputs, add, use, isWanted, isInLoop, outline }) {
  const said = make("p", { role: "status", id: "pick-said" });
  let [selector] = about.selectors;
  const found = make("code", {}, selector);
  const offered = about.selectors.map((one, i) => {
    const input = make("input", { type: "radio", name: "picked-selector", value: one });
    input.checked = i === 0;
    input.addEventListener("change", async () => {
      selector = found.textContent = one;
      said.textContent = await outline(one);
    });
    return make("label", {}, input, " ", make("code", {}, one));
  });
  // The fields that are proposed for a list, to choose from.
  const table = make("div", { id: "pick-fields" });
  const propose = (list) => {
    // In a loop, the rows are of that. The list goes into a field of them.
    const isInto = isInLoop();
    // Not after the iframe or shadow root that it is in.
    const from = [...list.selector.split(" >> ").at(-1).matchAll(/[.#]([A-Za-z][\w-]*)/g)].map(([, name]) => name);
    const into = make("input", { id: "pick-into", value: isInto ? nameOf({ names: from, text: "", kind: "items" }, taken()) : "", autocomplete: "off", spellcheck: "false" });
    const names = isInto ? new Set() : taken();
    const lines = list.fields.map((field) => {
      const name = nameOf({ names: field.names, text: "", kind: "text" }, names);
      if (field.keep) names.add(name);
      const kept = make("input", { type: "checkbox", "aria-label": `Keep ${name}` });
      kept.checked = field.keep;
      const input = make("input", { value: name, class: "field-name", "aria-label": "Name", autocomplete: "off", spellcheck: "false" });
      const types = make("select", { "aria-label": `Type of ${name}` }, ...[...new Set([field.type, ...(field.type === "list" ? [] : ["string", "number", "integer", "url"]), ...(/^attr:(src|href)$/.test(field.get) ? ["file"] : [])])].map((type) => make("option", {}, type)));
      const values = make("ul", {}, ...field.values.map((value) => make("li", { title: value || undefined }, value === null ? "nothing" : value || "no text")));
      const row = make("tr", {}, make("td", {}, kept), make("td", {}, input), make("td", {}, types), make("td", {}, values), make("td", {}, make("code", {}, `${field.at}${field.get ? ` ${field.get}` : ""}`)));
      return { field, kept, input, types, row };
    });
    const build = async () => {
      const chosen = lines.filter(({ kept }) => kept.checked);
      const all = chosen.map(({ input }) => input.value.trim());
      const twice = all.find((name, i) => !name || all.indexOf(name) !== i || (!isInto && taken().has(name)));
      if (!chosen.length) return (said.textContent = "Keep at least one field");
      if (twice !== undefined) return (said.textContent = twice ? `There is a field ${twice} already` : "Each field needs a name");
      const fields = {};
      const output = {};
      const saved = [];
      for (const { field, input, types } of chosen) {
        const { at, get, all, clean, optional } = field;
        const type = types.value;
        if (type === "file") {
          const to = input.value.trim();
          saved.push({ do: "download", at, to: `row.${to}`, ...(optional && { onError: "continue" }) });
          output[to] = { type };
          continue;
        }
        // Without its number, a text must not be read as one.
        const cleaned = clean && (type === "number" || type === "integer") ? { clean } : {};
        fields[input.value.trim()] = { ...(at !== ":self" && { at }), ...(get && { get }), ...(all && { all }), ...cleaned, ...(optional && { optional }) };
        output[input.value.trim()] = type === "list" ? { type, items: { type: "string" } } : { type };
      }
      const name = into.value.trim();
      if (isInto && (!name || taken().has(name))) return (said.textContent = name ? `There is a field ${name} already` : "The list needs a name");
      const steps = [...(Object.keys(fields).length ? [{ do: "extract", fields }] : []), ...saved];
      const step = isInto ? { do: "each", at: list.selector, into: name, steps } : { do: "each", at: list.selector, steps: [...steps, { do: "emit" }] };
      // Files take their time.
      const trial = saved.length ? { ...step, max: 3 } : step;
      said.textContent = now.checked ? "Running it" : "";
      said.textContent = await add({ step, trial, output: isInto ? { [name]: { type: "list", items: { type: "object", fields: output } } } : output }, now.checked);
    };
    const all = make("input", { type: "checkbox", "aria-label": "Keep all" });
    const count = () => {
      const kept = lines.filter(({ kept }) => kept.checked).length;
      all.checked = kept === lines.length;
      all.indeterminate = kept > 0 && !all.checked;
    };
    all.addEventListener("change", () => lines.forEach(({ kept }) => (kept.checked = all.checked)));
    lines.forEach(({ kept }) => kept.addEventListener("change", count));
    count();
    const head = ["Name", "Type", "First values", "From"].map((text) => make("th", { scope: "col" }, text));
    table.replaceChildren(
      ...(isInto ? [make("div", { class: "line" }, make("label", { for: "pick-into" }, "A list in each row, named"), into)] : []),
      make("table", {}, make("thead", {}, make("tr", {}, make("th", { scope: "col" }, make("label", {}, all, " Keep")), ...head)), make("tbody", {}, ...lines.map(({ row }) => row))),
      make("div", { class: "line" },
        make("button", { type: "button", class: "main", id: "pick-build", onclick: build }, `Extract these from all ${list.count}`),
        make("button", { type: "button", id: "pick-back", title: "Back to what can be done with the element", onclick: back }, "Back")),
    );
    single.hidden = true;
    panel.classList.add("lists");
    lines[0]?.input.focus();
    outline(list.selector);
  };
  const back = () => {
    table.replaceChildren();
    single.hidden = false;
    panel.classList.remove("lists");
    said.textContent = "";
    single.querySelector("button").focus();
    outline(selector);
  };
  const proposed = about.lists.filter((list) => list.fields.length);
  const lists = proposed.map((list) => {
    // One in another can have as many.
    const isAlone = proposed.filter((other) => countOf(other) === countOf(list)).length === 1;
    return make("button", { type: "button", "data-list": list.selector, title: list.selector, onclick: () => propose(list) }, `Extract the list of ${countOf(list)}${isAlone ? "" : `: ${list.selector}`}`);
  });

  const isField = stepsFor(about, selector, "", taken(), inputs()).some(({ step }) => step.do === "fill" || step.do === "select");
  let value;
  if (about.options) value = make("select", { id: "pick-value" }, ...about.options.map((option) => make("option", {}, option)));
  else if (isField) value = make("input", { id: "pick-value", autocomplete: "off", spellcheck: "false", placeholder: "${input.name} for a value of the run" });
  const now = make("input", { type: "checkbox", id: "pick-now" });
  now.checked = isRunNow;
  now.addEventListener("change", () => (isRunNow = now.checked));
  const act = async (i) => {
    const chosen = stepsFor(about, selector, value?.value ?? "", taken(), inputs())[i];
    said.textContent = now.checked ? "Running it" : "";
    said.textContent = await add(chosen, now.checked);
  };
  const offers = stepsFor(about, selector, "", taken(), inputs()).map(({ title, step, isSeldom }, i) =>
    ({ isSeldom, button: make("button", { type: "button", "data-step": step.do, onclick: () => act(i) }, title) }));
  const buttons = (seldom) => offers.filter(({ isSeldom = false }) => isSeldom === seldom).map(({ button }) => button);
  const put = make("button", { type: "button", id: "pick-use", onclick: async () => (said.textContent = await use(selector)) }, "Put the selector in the selected step");
  // What is used rather than read is seldom picked for the list that it is in.
  const isUsed = about.isNext || isField || about.checked !== undefined || about.kind === "button" || (about.tag === "input" && about.kind === "file");
  const isPut = isWanted();
  const likely = [...(isPut ? [put] : []), ...(isUsed ? [...buttons(false), ...lists] : [...lists, ...buttons(false)])];
  likely[0].classList.add("main");
  const name = about.text || about.shown || about.names[0] || "";
  const single = make("div", {},
    make("p", { class: "help", id: "pick-found" }, "Found by ", found),
    // The next element may have more or fewer before it.
    ...(isInLoop() && /:nth-of-type\(/.test(selector) ? [make("p", { class: "help", id: "pick-counts" }, "It is only found by counting, which may give something else for the next one. Check the rows.")] : []),
    ...(value ? [make("div", { class: "line" }, make("label", { for: "pick-value" }, about.options ? "Option" : "Value"), value)] : []),
    make("div", { class: "line" }, ...likely),
    make("details", { class: "more", id: "pick-more" },
      make("summary", {}, "More ", make("span", { class: "help" }, "other actions and selectors")),
      make("div", { class: "line" }, ...buttons(true), ...(isPut ? [] : [put])),
      make("fieldset", { id: "pick-selectors" }, make("legend", {}, "Selector"), ...offered)),
  );
  panel.classList.remove("lists");
  panel.replaceChildren(
    make("p", {}, make("strong", {}, about.kind), name ? ` “${name.length > 120 ? `${name.slice(0, 120)}...` : name}”` : ""),
    single,
    table,
    make("label", {}, now, " Run a new step at once"),
    said,
  );
}

let isRunNow = true;
