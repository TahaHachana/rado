// The borders between the parts of the page, which can be moved.

const $ = (id) => document.getElementById(id);

/** How small and how large a part can be, in percent. */
const [LEAST, MOST] = [15, 80];

/** What each border sets, by whether the site is shown. */
const sizes = {
  "split-down": { false: "steps", true: "steps-live" },
  // Without the site, the form is as high as the steps beside it.
  "split-form": { false: "form-live", true: "form-live" },
  "split-across": { false: "left", true: "left-live" },
};

const bot = $("bot");
const isLive = () => bot.classList.contains("live");
const nameOf = (border) => sizes[border.id][isLive()];
const sizeOf = (border) => parseFloat(getComputedStyle(bot).getPropertyValue(`--${nameOf(border)}`));

function tell(border) {
  border.setAttribute("aria-valuenow", Math.round(sizeOf(border)));
}

/** Sets the size of a part, or that from the start without one. */
function set(border, size) {
  if (size === undefined) bot.style.removeProperty(`--${nameOf(border)}`);
  else bot.style.setProperty(`--${nameOf(border)}`, `${Math.min(MOST, Math.max(LEAST, size)).toFixed(1)}%`);
  tell(border);
}

function keep() {
  const kept = known.map((name) => [name, bot.style.getPropertyValue(`--${name}`)]).filter(([, size]) => size);
  // A cookie, as for the view that was used last.
  document.cookie = `rado-sizes=${kept.map(([name, size]) => `${name}:${parseFloat(size)}`).join("/")}; max-age=31536000; samesite=strict`;
}

const known = [...new Set(Object.values(sizes).flatMap(Object.values))];
for (const [, name, size] of (/(?:^|; )rado-sizes=([^;]*)/.exec(document.cookie)?.[1] ?? "").matchAll(/([a-z-]+):([\d.]+)/g)) {
  if (known.includes(name) && size >= LEAST && size <= MOST) bot.style.setProperty(`--${name}`, `${Number(size)}%`);
}

for (const id of Object.keys(sizes)) {
  const border = $(id);
  const isDown = id !== "split-across";
  // The steps are below the site, and above the run without it.
  const isBelow = () => id === "split-down" && isLive();
  border.setAttribute("aria-valuemin", LEAST);
  border.setAttribute("aria-valuemax", MOST);
  border.addEventListener("pointerdown", (event) => {
    if (event.button !== 0) return;
    event.preventDefault();
    border.focus();
    border.setPointerCapture(event.pointerId);
  });
  border.addEventListener("pointermove", (event) => {
    if (!border.hasPointerCapture(event.pointerId)) return;
    const box = bot.getBoundingClientRect();
    const down = ((event.clientY - box.top) / box.height) * 100;
    set(border, isDown ? (isBelow() ? 100 - down : down) : ((event.clientX - box.left) / box.width) * 100);
  });
  border.addEventListener("lostpointercapture", keep);
  border.addEventListener("dblclick", () => {
    set(border);
    keep();
  });
  border.addEventListener("keydown", ({ key }) => {
    const larger = isDown ? (isBelow() ? "ArrowUp" : "ArrowDown") : "ArrowRight";
    const smaller = isDown ? (isBelow() ? "ArrowDown" : "ArrowUp") : "ArrowLeft";
    if (key !== larger && key !== smaller) return;
    set(border, sizeOf(border) + (key === larger ? 2 : -2));
    keep();
  });
}

const tellAll = () => Object.keys(sizes).forEach((id) => tell($(id)));
new MutationObserver(tellAll).observe(bot, { attributeFilter: ["class"] });
tellAll();
