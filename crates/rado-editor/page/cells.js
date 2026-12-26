// Tables of rows whose values can be chosen.

/** How much of a value a cell shows. */
const TEXT = 200;

export const shorten = (text) => (text.length > TEXT ? `${text.slice(0, TEXT)}...` : text);
export const written = (value) => (typeof value === "string" ? value : JSON.stringify(value));

/** Lets a person choose a cell of `table` with the mouse or the arrows, which `act` is told of. */
export function walkCells(table, act) {
  const choose = (cell) => {
    if (!cell) return;
    for (const old of table.querySelectorAll("td[tabindex='0'], td[aria-selected]")) {
      old.tabIndex = -1;
      old.removeAttribute("aria-selected");
    }
    cell.tabIndex = 0;
    cell.setAttribute("aria-selected", true);
    cell.focus();
    act(cell);
  };
  table.addEventListener("click", ({ target }) => choose(target.closest("td")));
  table.addEventListener("keydown", (event) => {
    const cell = event.target.closest("td");
    const inLine = (step) => {
      let line = cell.parentElement;
      // Some may be hidden.
      do line = line[step]; while (line && !line.checkVisibility());
      return line?.children[cell.cellIndex];
    };
    const to = {
      ArrowRight: () => cell.nextElementSibling,
      ArrowLeft: () => cell.previousElementSibling,
      ArrowDown: () => inLine("nextElementSibling"),
      ArrowUp: () => inLine("previousElementSibling"),
    }[event.key];
    if (!cell || !to) return;
    event.preventDefault();
    const next = to();
    if (next?.tagName === "TD") choose(next);
  });
}
