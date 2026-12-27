// What was picked in the live page, beside the element there (EDT-12).

const $ = (id) => document.getElementById(id);

/** How far it is from the element. */
const GAP = 6;
/** Less room than this is no use for it. */
const LEAST = 160;

export class Beside {
  /** `boxOf` says where a box of the page is on the screen, and `back` gives the keyboard to the site again. */
  constructor({ boxOf, back }) {
    Object.assign(this, { boxOf, back });
    $("picked-close").addEventListener("click", () => this.close(true));
    $("picked").addEventListener("keydown", (event) => {
      if (event.key !== "Escape") return;
      event.stopPropagation();
      this.close(true);
    });
    // The page moves, and nobody says where to.
    $("picture").addEventListener("wheel", () => ($("picked-outline").hidden = true), { passive: true });
    const resized = new ResizeObserver(() => this.place());
    // What is in it can grow while it has all the room that it was given.
    for (const id of ["screen", "picked", "picked-panel"]) resized.observe($(id));
  }

  /** Shows it for an element with this box in the page. Returns where its contents go. */
  open(box) {
    this.box = box;
    $("picked").hidden = false;
    $("picked").classList.remove("done");
    $("picked-outline").hidden = !box;
    return $("picked-panel");
  }

  close(isBack) {
    if ($("picked").hidden) return;
    $("picked").hidden = $("picked-outline").hidden = true;
    $("picked-panel").replaceChildren();
    if (isBack) this.back();
  }

  /** Leaves only what was said of the new step, where it is not in the way of the next element. */
  done() {
    if ($("picked").hidden) return;
    const hadFocus = $("picked").contains(document.activeElement);
    $("picked").classList.add("done");
    $("picked-outline").hidden = true;
    $("picked").removeAttribute("style");
    if (hadFocus) this.back();
  }

  /** Below the element or above it, or else beside it, or else over it. */
  place() {
    const [panel, screen] = [$("picked"), $("screen")];
    if (panel.hidden || panel.classList.contains("done")) return;
    panel.style.maxHeight = "";
    const [w, h] = [screen.clientWidth, screen.clientHeight];
    const [width, height] = [panel.offsetWidth, panel.offsetHeight];
    const within = (n, most) => Math.max(0, Math.min(n, most));
    const at = this.box ? this.boxOf(this.box) : { left: 0, right: 0, top: 0, bottom: 0 };
    const [left, right, top, bottom] = [within(at.left, w), within(at.right, w), within(at.top, h), within(at.bottom, h)];
    Object.assign($("picked-outline").style, { left: `${at.left}px`, top: `${at.top}px`, width: `${at.right - at.left}px`, height: `${at.bottom - at.top}px` });
    const [below, above] = [h - bottom - GAP, top - GAP];
    let [x, y, room] = [within(left, w - width), 0, h];
    // A table of fields needs the room more than the element, which was seen already.
    if (panel.querySelector(".lists") && height > Math.max(below, above)) y = within(h - height, h);
    else if (height <= below) y = bottom + GAP;
    else if (height <= above) y = top - GAP - height;
    else if (width <= w - right - GAP) [x, y] = [right + GAP, within(top, h - height)];
    else if (width <= left - GAP) [x, y] = [left - GAP - width, within(top, h - height)];
    else if (Math.max(below, above) >= LEAST) {
      room = Math.max(below, above);
      y = below >= above ? bottom + GAP : 0;
    } else y = within(h - height, h);
    Object.assign(panel.style, { left: `${x}px`, top: `${y}px`, maxHeight: `${room}px` });
  }
}
