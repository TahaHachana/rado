// The editor's page. What comes from bots and sites is only ever set as text (SAF-4).

const $ = (id) => document.getElementById(id);

/** An element with attributes and children. Strings become text. */
function make(tag, attributes = {}, ...children) {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes)) element.setAttribute(name, value);
  element.append(...children);
  return element;
}

// Talking with rado.

const waiting = new Map();
let socket;
let calls = 0;

function connect() {
  const token = location.hash.slice(1);
  if (!token) return problem("This address is not complete. Open the one that rado edit printed.");
  socket = new WebSocket(`ws://${location.host}/socket`, ["rado", token]);
  socket.onmessage = ({ data }) => {
    const message = JSON.parse(data);
    if (message.method) return told[message.method]?.(message.params);
    const { resolve, reject } = waiting.get(message.id) ?? {};
    waiting.delete(message.id);
    if (message.error) reject?.(new Error(message.error.message));
    else resolve?.(message.result);
  };
  socket.onclose = () => {
    for (const { reject } of waiting.values()) reject(new Error("rado does not answer"));
    waiting.clear();
    problem("Not connected: rado edit has ended, or this address is of an earlier one.");
    setTimeout(connect, 1000);
  };
}

function ask(method, params = {}) {
  return new Promise((resolve, reject) => {
    if (socket?.readyState !== WebSocket.OPEN) return reject(new Error("rado does not answer"));
    const id = ++calls;
    waiting.set(id, { resolve, reject });
    socket.send(JSON.stringify({ jsonrpc: "2.0", id, method, params }));
  });
}

const told = {
  state({ file, bot, window }) {
    problem("");
    $("file").textContent = file;
    $("create").hidden = bot !== null;
    $("bot").hidden = bot === null;
    if (bot) {
      $("name").textContent = bot.name;
      document.title = `${bot.name} - rado`;
      $("steps").replaceChildren(list(bot.steps));
    }
    told.window(window, bot !== null);
  },
  window({ state, errors = [], ignoredSettings = [] }, hasBot = true) {
    const words = {
      closed: hasBot ? "Chrome is closed" : "",
      opening: "Chrome is opening",
      open: "Chrome is open",
      failed: "Chrome is not open",
    };
    const ignored = ignoredSettings.length ? `, without the settings ${ignoredSettings.join(", ")}` : "";
    $("window").textContent = words[state] + ignored;
    $("open-window").hidden = !hasBot || (state !== "closed" && state !== "failed");
    problem(errors.map((error) => error.message).join("\n"));
  },
};

function problem(text) {
  $("problem").textContent = text;
  $("problem").hidden = !text;
}

// The steps.

function list(steps) {
  return make("ol", {}, ...steps.map((step) => {
    const lists = [["", step.steps], ["else", step.else], ...(step.any ?? []).map((steps) => ["or", steps])];
    return make(
      "li",
      {},
      make("div", { class: "step" }, make("code", {}, step.do), " ", make("span", { class: "id" }, step.id)),
      ...lists.filter(([, steps]) => steps?.length).flatMap(([name, steps], i) =>
        name && !(name === "or" && i === 0) ? [make("span", { class: "list" }, name), list(steps)] : [list(steps)]),
    );
  }));
}

$("create").addEventListener("submit", async (event) => {
  event.preventDefault();
  try {
    await ask("create", Object.fromEntries(new FormData(event.target)));
  } catch (error) {
    problem(error.message);
  }
});
$("open-window").addEventListener("click", () => ask("openWindow").catch((error) => problem(error.message)));

connect();
