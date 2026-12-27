// What step types look like (EDT-15). The name of the type is always beside the icon.

import { make } from "./make.js";
import { isFlow } from "./model.js";

/** Kinds of steps, each with its colour, and what the steps of that kind look like on 16 by 16 dots. */
const stepKinds = {
  go: { title: "Go to pages", types: {
    goto: "M2 8h11M9 4l4 4-4 4",
    visit: "M7 3H3v10h10V9M9.5 2.5h4v4M13.5 2.5 7.5 8.5",
    back: "M14 8H3M7 4 3 8l4 4",
    forward: "M2 8h11M9 4l4 4-4 4M2 4v8",
    reload: "M13 8a5 5 0 1 1-1.5-3.6M13.3 2v3.2h-3.2",
  } },
  use: { title: "Use the page", types: {
    click: "M4 2.5l9 5.2-4 1.1-1.8 3.9z",
    hover: "M8 8l5.500 2-2.300 1-1 2.500zM2.500 2.500h8v3M2.500 2.500v8h3",
    remove: "M3 4.500h10M6 4.500v-2h4v2M4.500 4.500l.5 9h6l.5-9",
    style: "M8 2.500s4 4.500 4 7a4 4 0 0 1-8 0c0-2.500 4-7 4-7z",
    fill: "M10.8 2.6l2.6 2.6-7.8 7.8-3.1.5.5-3.1zM9.2 4.2l2.6 2.6",
    select: "M2.5 4.5h11v7h-11zM6 7l2 2 2-2",
    check: "M3 3h10v10H3zM5.5 8l2 2 3.2-4",
    press: "M2 4.500h12v7H2zM5 9.300h6M4.8 6.800h.1M8 6.800h.1M11.2 6.800h.1",
    upload: "M8 10.500v-8M5 5.500l3-3 3 3M3 10v3.500h10V10",
    js: "M5.5 4 2 8l3.5 4M10.5 4 14 8l-3.5 4",
  } },
  read: { title: "Read and output", types: {
    extract: "M3 5V3h2M11 3h2v2M13 11v2h-2M5 13H3v-2M5.5 8h5",
    set: "M3 6h10M3 10h10",
    download: "M3 2.500h6l4 4v7H3zM9 2.500v4h4M8 7v4M6 9.300l2 2 2-2",
    screenshot: "M2.500 5h2.500l1-1.500h4L11 5h2.500v8h-11zM8 6.800a2 2 0 1 0 0 4 2 2 0 0 0 0-4z",
    pdf: "M4 2.500h5l3 3v8H4zM9 2.500v3h3M6 8h4M6 10.500h4",
    session: "M5.500 7V5a2.500 2.500 0 0 1 5 0v2M3.500 7h9v6.500h-9zM8 9.500v1.500",
    cookies: "M8 2.500a5.500 5.500 0 1 0 5.500 5.500A2.500 2.500 0 0 1 10.500 5.500 2.500 2.500 0 0 1 8 2.500zM6 7h.1M9.500 9h.1M6.500 10.500h.1",
    emit: "M8 2.500v7.500M4.8 7 8 10.2 11.2 7M3 13.500h10",
  } },
  repeat: { title: "Repeat", types: {
    each: "M3 7.500V6a2 2 0 0 1 2-2h7.500M10.5 2l2 2-2 2M13 8.500V10a2 2 0 0 1-2 2H3.500M5.5 10l-2 2 2 2",
    paginate: "M3 5h7v8.500H3zM6 5V2.500h7V11h-3",
    while: "M13 8a5 5 0 1 1-1.500-3.600M13.300 2v3.200h-3.200M6 8l1.500 1.500L10.300 6.500",
    each_option: "M2.500 2.500h11v4h-11zM9.500 4l1 1 1-1M4 9h8M4 11.300h8M4 13.500h8",
    load_more: "M8 3v10M3 8h10",
    scroll: "M8 2.500v11M5 10.500l3 3 3-3M5 5.500l3-3 3 3",
  } },
  flow: { title: "Decide and wait", types: {
    if: "M3 8h3l4-4h3M6 8l4 4h3M11.5 2.5 13 4l-1.5 1.500M11.5 10.5 13 12l-1.5 1.5",
    try: "M8 2l5 2v4c0 3-2.2 5-5 6-2.8-1-5-3-5-6V4zM5.8 8l1.7 1.7 2.8-3.2",
    within: "M2.5 2.500h11v11h-11zM5.5 5.500h5v5h-5z",
    wait: "M8 2.500a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11zM8 5v3l2 1.5",
    fail: "M8 2.500a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11zM6 6l4 4M10 6l-4 4",
    stop: "M8 2.500a5.5 5.5 0 1 0 0 11 5.5 5.5 0 0 0 0-11zM6 6h4v4H6z",
  } },
};

/** The same for the stages of a flow, in the colours of steps. */
const stageKinds = {
  go: { title: "Get rows", types: {
    bot: "M3 6h10v7H3zM8 6V3M6.800 2.500h2.400M6 9h.1M10 9h.1M6.500 11.200h3",
    read: "M4 2.500h5l3 3v8H4zM9 2.500v3h3M6 8h4M6 10.500h4",
  } },
  repeat: { title: "Combine rows", types: {
    merge: "M2 4h3l4 4h5M2 12h3l4-4M11.500 5.500 14 8l-2.500 2.500",
    join: "M6 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM10 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8z",
  } },
  use: { title: "Change rows", types: {
    set: "M3 6h10M3 10h10",
    split: "M2 8h4M6 8l4-4.500h4M6 8h8M6 8l4 4.500h4",
    group: "M3 3h10M3 6h10M3 9h10M8 9v4.500M6 11.500l2 2 2-2",
  } },
  flow: { title: "Choose rows", types: {
    filter: "M2.500 3h11L9.500 8v5l-3-1.500V8z",
    unique: "M3 3h7v7H3zM6 13h7V6",
    sort: "M5 3v10M2.500 10.500 5 13l2.500-2.500M9 4h5M9 8h3.500M9 12h2",
    limit: "M3 4h10M3 7h10M2 10.500h12M6 13.500h4",
  } },
  read: { title: "Compare runs", types: {
    store: "M3 4c0-2 10-2 10 0s-10 2-10 0zM3 4v8c0 2 10 2 10 0V4M3 8c0 2 10 2 10 0",
  } },
};

/** What each stage does, as people say it. */
const titles = {
  bot: "Run a bot",
  read: "Take the rows of a file",
  merge: "Put the rows of several bots together",
  join: "Add what another source knows about each row",
  set: "Set or change fields",
  split: "Make a row for each item of a list",
  group: "Sum up the rows that belong together",
  filter: "Let only some rows through",
  unique: "Leave out rows that come twice in a run",
  sort: "Put the rows in order",
  limit: "Take only the first rows",
  store: "Find what is new since the last run",
};
export const titleOf = (type) => titles[type] ?? type;

export const kinds = () => (isFlow() ? stageKinds : stepKinds);

export const kindOf = (type) => Object.keys(kinds()).find((kind) => Object.hasOwn(kinds()[kind].types, type)) ?? "flow";

/** The icon of a step type. A type that is new in the format has a dot. */
export function icon(type) {
  const kind = kindOf(type);
  const space = document.getElementById("graph-lines").namespaceURI;
  const [drawing, path] = ["svg", "path"].map((name) => document.createElementNS(space, name));
  drawing.setAttribute("viewBox", "0 0 16 16");
  path.setAttribute("d", kinds()[kind].types[type] ?? "M7 8h2");
  drawing.append(path);
  return make("span", { class: "icon", "aria-hidden": "true", "data-kind": kind }, drawing);
}
