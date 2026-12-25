// Rows of tabs, of which one is chosen.

/** Marks the chosen tab. The arrow keys go to the others from there. */
export function chooseTab(row, isChosen) {
  for (const tab of row.children) {
    tab.setAttribute("aria-selected", isChosen(tab));
    tab.tabIndex = isChosen(tab) ? 0 : -1;
  }
}

/** Lets the arrow keys choose the tab beside. */
export function walkTabs(row, choose) {
  row.addEventListener("keydown", ({ key }) => {
    const step = { ArrowRight: 1, ArrowLeft: -1 }[key];
    if (!step) return;
    const tabs = [...row.children].filter((tab) => tab.checkVisibility());
    const next = tabs.at((tabs.indexOf(document.activeElement) + step) % tabs.length);
    choose(next);
    next.focus();
  });
}
