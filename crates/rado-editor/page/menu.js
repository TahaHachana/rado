// The menu of a step (EDT-17): what can be done to it, each with its keys.

const $ = (id) => document.getElementById(id);

export class Menu {
  /** `act` does what is chosen, `prepare` is called before the menu shows, and `leave` gives the focus back. */
  constructor({ act, prepare, leave }) {
    const menu = $("step-menu");
    Object.assign(this, { menu, prepare, leave });
    menu.addEventListener("click", ({ target }) => {
      const name = target.closest("button")?.dataset.act;
      if (!name) return;
      this.close();
      act(name);
    });
    menu.addEventListener("keydown", (event) => {
      const items = [...menu.querySelectorAll("button")].filter((item) => !item.disabled && item.checkVisibility());
      const at = items.indexOf(document.activeElement);
      const to = {
        ArrowDown: () => items[(at + 1) % items.length].focus(),
        ArrowUp: () => items.at(at - 1).focus(),
        Home: () => items[0].focus(),
        End: () => items.at(-1).focus(),
        Escape: () => this.close(),
        Tab: () => this.close(),
      }[event.key];
      if (!to) return;
      event.preventDefault();
      event.stopPropagation();
      to();
    });
    // Chrome would close it itself when the button that opened it is let go, so that is done here.
    document.addEventListener("pointerdown", ({ target }) => this.isOpen && !menu.contains(target) && this.hide(), true);
    window.addEventListener("blur", () => this.hide());
    window.addEventListener("resize", () => this.hide());
    menu.addEventListener("contextmenu", (event) => event.preventDefault());
  }

  get isOpen() {
    return this.menu.matches(":popover-open");
  }

  /** Opens it at a place, or as near to that as it fits. */
  open(x, y) {
    this.prepare(this.menu);
    if (!this.isOpen) this.menu.showPopover();
    const { width, height } = this.menu.getBoundingClientRect();
    const within = (place, size, all) => `${Math.max(8, Math.min(place, all - size - 8))}px`;
    Object.assign(this.menu.style, { left: within(x, width, innerWidth), top: within(y, height, innerHeight) });
    this.menu.querySelector("button:not(:disabled)")?.focus();
  }

  hide() {
    if (this.isOpen) this.menu.hidePopover();
  }

  close() {
    if (!this.isOpen) return;
    this.menu.hidePopover();
    this.leave();
  }
}
