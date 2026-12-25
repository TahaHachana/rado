// What Chrome draws outside of the page (EDT-11): the editor's own dialogs, lists and choices of files, and what it cannot
// show. All texts are from the site, and only ever set as text (SAF-4).

import { make } from "./make.js";

const $ = (id) => document.getElementById(id);

/** How much may be given to a site at once, as in rado, and in how large parts it is sent. */
const MOST = 100 * 1024 * 1024;
const PART = 1024 * 1024;

const types = { color: "a colour", date: "a date", "datetime-local": "a date and time", month: "a month", time: "a time", week: "a week" };

export class Ask {
  /**
   * `ask`, `tell` and `send` talk with rado, the last with bytes. `back` gives the keyboard to the site again, and `boxOf` says
   * where a box of the page is on the screen.
   */
  constructor({ ask, tell, send, complain, back, boxOf }) {
    Object.assign(this, { ask, tell, send, complain, back, boxOf });
    $("ask").addEventListener("submit", (event) => {
      event.preventDefault();
      this.answer(true);
    });
    $("ask").addEventListener("keydown", (event) => {
      // They are not meant for the editor.
      if (!/^F\d/.test(event.key)) event.stopPropagation();
      if (event.key !== "Escape") return;
      event.preventDefault();
      this.answer(false);
    });
    $("to-window").addEventListener("click", () => this.move(true));
    $("unshown-window").addEventListener("click", () => this.move(true));
    $("to-editor").addEventListener("click", () => this.move(false));
  }

  move(window) {
    this.ask("move", { window }).catch((error) => this.complain(error.message));
  }

  /** What rado says is asked, or null. */
  show(about, unshown) {
    $("unshown").hidden = !unshown;
    $("unshown").firstElementChild.textContent = unshown ? `The site asks for ${unshown}, which cannot be shown here.` : "";
    if (about?.id === this.about?.id) return;
    // What it was asked before was answered, or its page is gone.
    const hadFocus = $("ask").contains(document.activeElement) || document.activeElement === document.body;
    this.about = about;
    this.value = () => null;
    $("ask").hidden = !about;
    $("ask").classList.toggle("list", about?.kind === "list");
    $("ask").removeAttribute("style");
    $("ask").replaceChildren();
    if (!about) return hadFocus && this.back();
    if (about.kind === "list") this.showList(about);
    else this.showDialog(about);
  }

  showDialog({ kind, message, value, host, many, accept }) {
    const title = make("h2", { id: "ask-title" }, host ? `${host} ${kind === "files" ? "asks for files" : "says"}` : `Choose ${types[kind]}`);
    const parts = [title];
    if (kind === "beforeunload") title.textContent = "Leave this page?";
    const text = kind === "beforeunload" ? "What you changed on it may not be saved." : message;
    if (text) parts.push(make("p", { id: "ask-text" }, text));
    let field;
    if (kind === "prompt") field = make("input", { value: value ?? "", autocomplete: "off", "aria-labelledby": "ask-title ask-text" });
    if (types[kind]) {
      const { min, max, step } = this.about;
      field = make("input", { type: kind, value, min: min || undefined, max: max || undefined, step: step || undefined, "aria-labelledby": "ask-title" });
    }
    if (kind === "files") {
      field = make("input", { type: "file", multiple: many, accept: accept || undefined, required: true, "aria-labelledby": "ask-title" });
      this.files = () => [...field.files];
    } else this.files = () => [];
    if (field) {
      parts.push(field);
      if (kind !== "files") this.value = () => field.value;
    }
    const yes = make("button", { id: "ask-yes" }, kind === "beforeunload" ? "Leave" : "OK");
    const no = make("button", { type: "button", id: "ask-no", onclick: () => this.answer(false) }, kind === "beforeunload" ? "Stay" : "Cancel");
    parts.push(make("div", { class: "line" }, yes, ...(kind === "alert" ? [] : [no])));
    $("ask").replaceChildren(make("div", { role: "alertdialog", "aria-labelledby": "ask-title", "aria-describedby": text ? "ask-text" : undefined }, ...parts));
    (field ?? yes).focus();
    if (kind === "prompt") field.select();
  }

  showList({ options, box, isInMain }) {
    this.files = () => [];
    const rows = options.length + new Set(options.map(({ group }) => group).filter((group) => group !== null)).size;
    const list = make("select", { "aria-label": "Choose one", size: Math.min(Math.max(rows, 2), 12) });
    let group;
    options.forEach((option, i) => {
      if (option.hidden) return;
      if (option.group !== null && group?.label !== option.group) list.append((group = make("optgroup", { label: option.group })));
      const shown = make("option", { value: i, disabled: option.disabled, selected: option.selected }, option.text);
      (option.group === null ? list : group).append(shown);
    });
    this.value = () => (list.value === "" ? null : Number(list.value));
    // Moving through it with the keys chooses nothing yet.
    list.addEventListener("click", ({ target }) => target.closest("option:enabled") && this.answer(true));
    list.addEventListener("keydown", ({ key }) => (key === "Enter" || key === " " || key === "Tab") && this.answer(key !== "Tab"));
    list.addEventListener("blur", () => this.answer(false));
    $("ask").replaceChildren(list);
    const at = this.boxOf(isInMain ? box : null);
    const screen = $("screen").getBoundingClientRect();
    list.style.minWidth = `${at.right - at.left}px`;
    // Below its field, or as much higher as it needs.
    const [width, height] = [list.offsetWidth, list.offsetHeight];
    $("ask").style.left = `${Math.max(0, Math.min(at.left, screen.width - width))}px`;
    $("ask").style.top = `${Math.max(0, Math.min(at.bottom, screen.height - height))}px`;
    list.focus();
  }

  async answer(ok) {
    if (!this.about || this.answered === this.about.id) return;
    const { id } = this.about;
    const files = ok ? this.files() : [];
    const value = this.value();
    if (files.reduce((sum, { size }) => sum + size, 0) > MOST) return this.complain("Files of more than 100 MB cannot be given at once");
    this.answered = id;
    this.back();
    try {
      for (const file of files) {
        this.tell("file", { name: file.name });
        for (let at = 0; at < file.size; at += PART) this.send(file.slice(at, at + PART));
      }
      await this.ask("answer", { id, ok, value });
    } catch (error) {
      this.complain(error.message);
    }
  }
}
