// What was picked in Chrome, and what can be done with it (EDT-4, EDT-6).

import { make } from "./make.js";

/** A name for a field, from what a page calls an element. */
export function nameOf(about, taken) {
  const words = [...about.names, about.text].map((name) => name.trim()).find((name) => /[a-z]/i.test(name) && name.length <= 40) ?? about.kind;
  const parts = words.normalize("NFKD").replace(/[^A-Za-z0-9]+/g, " ").trim().split(" ").slice(0, 4);
  const camel = parts.map((part, i) => (i ? part[0].toUpperCase() + part.slice(1) : part[0].toLowerCase() + part.slice(1))).join("");
  const base = /^[a-z]/.test(camel) ? camel : `field${camel}`;
  let name = base;
  for (let n = 2; taken.has(name); n++) name = `${base}${n}`;
  return name;
}

const isButton = /^(button|submit|reset|image|file|hidden|checkbox|radio)$/;

/** How a value is read from it: what people call that, `get`, and the type of the field. */
function readings({ tag, kind, options }) {
  const text = { of: "text", type: "string" };
  if (kind === "link") return [text, { of: "address", get: "attr:href", type: "url" }];
  if (tag === "img") return [{ of: "address", get: "attr:src", type: "url" }];
  if (options || tag === "textarea" || (tag === "input" && !isButton.test(kind))) return [{ of: "value", get: "value", type: "string" }];
  return [text];
}

/**
 * The steps that fit what was picked: `{ title, step, output, trial }`. `trial` is what is run at once, if that is
 * another step. `value` is what the person typed for a field.
 */
export function stepsFor(about, at, value, taken) {
  const { tag, kind, options, checked, lists } = about;
  const name = nameOf(about, taken);
  const read = (from, { get }) => ({ ...(from !== ":self" && { at: from }), ...(get && { get }) });
  const steps = readings(about).map((reading) => ({
    title: `Extract its ${reading.of}`,
    step: { do: "extract", fields: { [name]: read(at, reading) } },
    output: { [name]: { type: reading.type } },
  }));
  if (options) steps.unshift({ title: "Choose", step: { do: "select", at, option: value } });
  else if (checked !== undefined) steps.unshift({ title: checked ? "Untick" : "Tick", step: { do: "check", at, ...(checked && { checked: false }) } });
  else if (tag === "textarea" || (tag === "input" && !isButton.test(kind))) steps.unshift({ title: "Fill", step: { do: "fill", at, value } });
  steps.push({ title: "Click", step: { do: "click", at } });
  for (const list of lists) {
    const [reading] = readings(about);
    const step = { do: "each", at: list.selector, steps: [{ do: "extract", fields: { [name]: read(list.inner, reading) } }] };
    steps.push({ title: `Loop over the ${list.count} like its ${list.tag}`, step, output: { [name]: { type: reading.type } }, trial: { ...step, max: 3 } });
  }
  if (kind === "link" || kind === "button") {
    const step = { do: "paginate", next: at, steps: [] };
    const paginate = { title: "Go through the pages with it", step, trial: { ...step, max: 2 } };
    if (about.isNext) steps.unshift(paginate);
    else steps.push(paginate);
  }
  return steps;
}

/**
 * Shows what was picked in `panel`. `add` adds a step, and runs it if its second argument says so; `use` puts a selector in the
 * selected step; `outline` shows a selector in the page and says what it matches.
 */
export function showPicked(panel, about, { taken, add, use, outline }) {
  const said = make("p", { role: "status", id: "pick-said" });
  let [selector] = about.selectors;
  const offered = about.selectors.map((one, i) => {
    const input = make("input", { type: "radio", name: "picked-selector", value: one });
    input.checked = i === 0;
    input.addEventListener("change", async () => {
      selector = one;
      said.textContent = await outline(one);
    });
    return make("label", {}, input, " ", make("code", {}, one));
  });
  const isField = stepsFor(about, selector, "", taken()).some(({ step }) => step.do === "fill" || step.do === "select");
  let value;
  if (about.options) value = make("select", { id: "pick-value" }, ...about.options.map((option) => make("option", {}, option)));
  else if (isField) value = make("input", { id: "pick-value", autocomplete: "off", spellcheck: "false", placeholder: "${input.name} for a value of the run" });
  const now = make("input", { type: "checkbox", id: "pick-now" });
  now.checked = isRunNow;
  now.addEventListener("change", () => (isRunNow = now.checked));
  const act = async (i) => {
    const chosen = stepsFor(about, selector, value?.value ?? "", taken())[i];
    said.textContent = now.checked ? "Running it" : "";
    said.textContent = await add(chosen, now.checked);
  };
  const buttons = stepsFor(about, selector, "", taken()).map(({ title, step }, i) =>
    make("button", { type: "button", "data-step": step.do, onclick: () => act(i) }, title));
  const name = about.text || about.shown || about.names[0] || "";
  panel.replaceChildren(
    make("p", {}, make("strong", {}, about.kind), name ? ` “${name.length > 120 ? `${name.slice(0, 120)}...` : name}”` : ""),
    make("fieldset", { id: "pick-selectors" }, make("legend", {}, "Selector"), ...offered),
    ...(value ? [make("div", { class: "line" }, make("label", { for: "pick-value" }, about.options ? "Option" : "Value"), value)] : []),
    make("div", { class: "line" }, ...buttons, make("button", { type: "button", id: "pick-use", onclick: async () => (said.textContent = await use(selector)) }, "Put the selector in the selected step")),
    make("label", {}, now, " Run a new step at once"),
    said,
  );
}

let isRunNow = true;
