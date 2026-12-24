/** An element with attributes, listeners (`onclick`) and children. Strings only ever become text (SAF-4). */
export function make(tag, attributes = {}, ...children) {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes)) {
    if (name.startsWith("on")) element.addEventListener(name.slice(2), value);
    else if (value === true) element.setAttribute(name, "");
    else if (value !== undefined && value !== false) element.setAttribute(name, value);
  }
  element.append(...children.filter((child) => child !== undefined));
  return element;
}

export const button = (text, title, onclick) => make("button", { type: "button", title, "aria-label": title, onclick }, text);
