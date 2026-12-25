// The site in the editor (EDT-11): it shows pictures of the page, and passes on the person's mouse and keyboard.

import { Ask } from "./ask.js";
import { Beside } from "./beside.js";
import { make } from "./make.js";

const $ = (id) => document.getElementById(id);

const isMac = /mac/i.test(navigator.platform);
/** How far a line is, for wheels that count in lines. */
const LINE = 40;
/** The keys of the run (EDT-7), which it keeps while the site has the keyboard. */
const ofRun = ["F8", "F9", "F10", "F11"];

function modifiers(event) {
  // AltGr counts as Control and Alt on Windows, and only chooses another character.
  const isAltGraph = event.getModifierState("AltGraph");
  return (!isAltGraph && event.altKey ? 1 : 0) | (!isAltGraph && event.ctrlKey ? 2 : 0) | (event.metaKey ? 4 : 0) | (event.shiftKey ? 8 : 0);
}

export class Site {
  /** `ask` asks rado, and `tell` and `send` have no answer, the last for bytes. `leave` puts the focus after the site. */
  constructor({ ask, tell, send, complain, leave }) {
    Object.assign(this, { ask, tell, complain, leave });
    this.canvas = $("picture");
    this.context = this.canvas.getContext("bitmaprenderer");
    this.keys = $("site-keys");
    /** Keys that the page holds pressed, by their code. */
    this.held = new Map();
    this.came = this.drawn = this.asked = 0;
    this.listenToMouse();
    this.listenToKeys();
    const back = () => this.keys.focus({ preventScroll: true });
    this.questions = new Ask({ ask, tell, send, complain, back, boxOf: (box) => this.boxOf(box) });
    this.beside = new Beside({ back, boxOf: (box) => this.boxOf(box) });

    $("site-bar").addEventListener("click", ({ target }) => {
      const { go } = target.closest("button")?.dataset ?? {};
      if (go) this.browse({ go });
    });
    $("site-bar").addEventListener("submit", (event) => {
      event.preventDefault();
      // The field shows where the page is again once it is left.
      const address = $("address").value;
      this.keys.focus({ preventScroll: true });
      const isSame = address === this.about.tabs.find(({ id }) => id === this.about.shown)?.url;
      this.browse(isSame ? { go: "reload" } : { address });
    });
    $("address").addEventListener("focus", () => $("address").select());
    $("address").addEventListener("blur", () => this.about && this.show(this.about));
    $("site-tabs").addEventListener("change", ({ target }) => this.browse({ tab: target.value }));
  }

  /** What rado says of the pages. Null if they are in a window of their own. */
  show(about) {
    this.about = about;
    $("site").hidden = !about;
    $("bot").classList.toggle("live", Boolean(about));
    this.questions.show(about?.ask ?? null, about?.unshown);
    if (!about) return this.beside.close();
    const { tabs, shown, back, forward } = about;
    const page = tabs.find(({ id }) => id === shown);
    if (document.activeElement !== $("address")) $("address").value = page && page.url !== "about:blank" ? page.url : "";
    document.querySelector("[data-go=back]").disabled = !back;
    document.querySelector("[data-go=forward]").disabled = !forward;
    document.querySelector("[data-go=reload]").disabled = !page;
    $("address").disabled = !page;
    $("site-tabs").hidden = tabs.length < 2;
    $("site-tabs").replaceChildren(...tabs.map(({ id, url, title }) => make("option", { value: id, selected: id === shown }, title || url)));
    this.canvas.hidden = !page;
  }

  /** Shows a picture, unless a newer one was quicker. */
  async draw(data) {
    const number = ++this.came;
    const picture = await createImageBitmap(data).catch(() => null);
    this.tell("shown");
    if (!picture || number < this.drawn) return;
    this.drawn = number;
    if (this.canvas.width !== picture.width || this.canvas.height !== picture.height) {
      [this.canvas.width, this.canvas.height] = [picture.width, picture.height];
    }
    this.context.transferFromImageBitmap(picture);
  }

  async browse(where) {
    const asked = ++this.asked;
    try {
      await this.ask("browse", where);
      if (asked === this.asked) this.complain("");
    } catch (error) {
      // One that was given up for another is no news.
      if (asked === this.asked) this.complain(error.message);
    }
  }

  act(kind, act) {
    this.tell("act", { kind, ...act });
  }

  // The mouse.

  /** Where the mouse is in the page. */
  place(event) {
    const box = this.canvas.getBoundingClientRect();
    const scale = this.canvas.width / box.width || 1;
    return { x: (event.clientX - box.left) * scale, y: (event.clientY - box.top) * scale, modifiers: modifiers(event) };
  }

  /** Where a box of the page is in the screen. Without one, it is where the mouse was pressed last. */
  boxOf(box) {
    const screen = $("screen").getBoundingClientRect();
    const picture = this.canvas.getBoundingClientRect();
    const scale = picture.width / this.canvas.width || 1;
    if (!box) {
      const [left, bottom] = [parseFloat(this.keys.style.left) || 0, parseFloat(this.keys.style.top) || 0];
      return { left, right: left, top: bottom, bottom };
    }
    const left = picture.left - screen.left;
    const top = picture.top - screen.top;
    return { left: left + box[0] * scale, right: left + box[2] * scale, top: top + box[1] * scale, bottom: top + box[3] * scale };
  }

  listenToMouse() {
    const { canvas } = this;
    // It goes on outside of the picture while a button is held.
    let isHeld = false;
    const press = (event) => {
      event.preventDefault();
      isHeld = true;
      this.keys.focus({ preventScroll: true });
      // Input methods show their choices beside it.
      const box = $("screen").getBoundingClientRect();
      this.keys.style.left = `${event.clientX - box.left}px`;
      this.keys.style.top = `${event.clientY - box.top}px`;
      this.act("down", { ...this.place(event), button: event.button, buttons: event.buttons, count: event.detail });
    };
    canvas.addEventListener("mousedown", press);
    addEventListener("mousemove", (event) => {
      if (isHeld || event.target === canvas) this.act("move", { ...this.place(event), buttons: event.buttons });
    });
    // Or the last element would stay outlined.
    canvas.addEventListener("mouseleave", () => {
      if ($("pick").ariaPressed === "true" && !isHeld) this.act("move", { x: -1, y: -1, buttons: 0, modifiers: 0 });
    });
    addEventListener("mouseup", (event) => {
      if (!isHeld) return;
      isHeld = event.buttons !== 0;
      // Otherwise the browser would go back with some of the buttons.
      event.preventDefault();
      this.act("up", { ...this.place(event), button: event.button, buttons: event.buttons, count: event.detail });
    });
    for (const name of ["contextmenu", "auxclick", "dragstart"]) canvas.addEventListener(name, (event) => event.preventDefault());
    canvas.addEventListener("wheel", (event) => {
      // That zooms the editor.
      if (event.ctrlKey) return;
      event.preventDefault();
      const place = this.place(event);
      const scale = canvas.width / canvas.getBoundingClientRect().width || 1;
      const unit = [scale, LINE, canvas.height][event.deltaMode];
      this.act("wheel", { ...place, deltaX: event.deltaX * unit, deltaY: event.deltaY * unit });
    }, { passive: false });
  }

  // The keyboard. A field without a look has the focus, since only fields get what input methods write.

  listenToKeys() {
    const { keys } = this;
    keys.addEventListener("keydown", (event) => {
      if (ofRun.includes(event.key)) return;
      // The editor's own shortcuts are not meant.
      event.stopPropagation();
      if (event.isComposing || event.keyCode === 229 || event.key === "Dead") return;
      const { key, code, keyCode, location } = event;
      const shortcut = this.shortcut(event);
      if (shortcut === "paste") return;
      event.preventDefault();
      if (shortcut) return shortcut();
      const pressed = { key, code, keyCode, location, isRepeat: event.repeat, modifiers: modifiers(event) };
      this.held.set(code, pressed);
      this.act("key", { isDown: true, ...pressed });
    });
    keys.addEventListener("keyup", (event) => {
      if (ofRun.includes(event.key)) return;
      event.stopPropagation();
      this.release(event.code, modifiers(event));
      // Macs do not tell of others that were released before it.
      if (event.key === "Meta") this.releaseAll();
    });
    keys.addEventListener("blur", () => this.releaseAll());

    keys.addEventListener("compositionupdate", ({ data }) => this.act("compose", { text: data }));
    keys.addEventListener("compositionend", ({ data }) => {
      if (!data) this.act("compose", { text: "" });
      this.act("insert", { text: data });
      keys.value = "";
    });
    keys.addEventListener("input", ({ inputType, isComposing }) => {
      if (isComposing) return;
      // Such as from a list of emoji. What input methods write was sent already.
      if (!/Composition/.test(inputType) && keys.value) this.act("insert", { text: keys.value });
      keys.value = "";
    });
    keys.addEventListener("paste", (event) => {
      event.preventDefault();
      const text = event.clipboardData.getData("text/plain");
      if (text) this.ask("paste", { text }).catch((error) => this.complain(error.message));
    });
  }

  /** What a key does here rather than in the page. */
  shortcut(event) {
    const { key, shiftKey, altKey, ctrlKey, metaKey } = event;
    const isMain = (isMac ? metaKey : ctrlKey) && !altKey;
    const letter = isMain && !shiftKey && key.toLowerCase();
    if (letter === "v" || (key === "Insert" && shiftKey)) return "paste";
    if (letter === "c") return () => this.copy(false);
    if (letter === "x") return () => this.copy(true);
    if (letter === "r" || key === "F5") return () => this.browse({ go: "reload" });
    if (key === "F6") return () => (shiftKey ? $("address").focus() : this.leave());
    const isBack = isMac ? letter === "[" : altKey && key === "ArrowLeft";
    const isForward = isMac ? letter === "]" : altKey && key === "ArrowRight";
    if (isBack || isForward) return () => this.browse({ go: isBack ? "back" : "forward" });
  }

  release(code, modifiers) {
    const pressed = this.held.get(code);
    if (this.held.delete(code)) this.act("key", { ...pressed, isDown: false, isRepeat: false, modifiers });
  }

  releaseAll() {
    for (const code of [...this.held.keys()]) this.release(code, 0);
  }

  /** Puts what is selected in the page in the person's clipboard. */
  async copy(cut) {
    try {
      const { text } = await this.ask("copy", { cut });
      // Without a selection, what is in the clipboard stays.
      if (text) await navigator.clipboard.writeText(text);
    } catch (error) {
      this.complain(`This could not be copied: ${error.message}`);
    }
  }
}
