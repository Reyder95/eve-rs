// What the tabs and dialogs share: the state of the client and the server, and the calls to the
// launcher's commands. A tab never changes another tab's elements. It changes the state here and
// calls changed(), then every tab shows the new state.

export const { invoke } = window.__TAURI__.core;
export const { listen } = window.__TAURI__.event;
export const launcherWindow = window.__TAURI__.window.getCurrentWindow();

const STATUS_INTERVAL = 1000;

// The least time a step is shown for, since most finish too fast to read
const STEP_TIME = 600;

export const shared = {
  // The last status from client.rs, or null until the first arrives
  client: null,
  clientError: null,

  // Set while a client folder is being chosen
  choosingClient: false,

  // How many clients haven't opened their window yet
  gamesStarting: 0,

  // Set while the client is being patched or restored
  patching: false,

  // The last status from server.rs, or null until the first arrives
  server: null,
  serverError: null,

  // Set while the server is being started or stopped
  serverBusy: false,

  // The saved settings, from external.rs. When it's enabled, `server` is the external server's
  external: { enabled: false, address: null, port: 26002 },
};

const listeners = [];

// `show` is called after every change to the shared state
export function onChange(show) {
  listeners.push(show);
}

export function changed() {
  for (const show of listeners) {
    show();
  }
}

export async function loadClient() {
  try {
    shared.client = await invoke("client_status");
    shared.clientError = null;
  } catch (error) {
    shared.clientError = error;
  }

  changed();
}

// Counts the checks, so an answer that arrives after a newer check started is discarded
let lastCheck = 0;

export async function checkServer() {
  lastCheck += 1;
  const thisCheck = lastCheck;

  let server = shared.server;
  let failure = null;

  try {
    server = await invoke("server_status");
  } catch (error) {
    failure = error;
  }

  if (thisCheck !== lastCheck) {
    return;
  }

  shared.server = server;
  shared.serverError = failure;
  changed();
}

export async function watchServer() {
  if (!shared.serverBusy) {
    await checkServer();
  }

  setTimeout(watchServer, STATUS_INTERVAL);
}

export function serverStartedHere() {
  return shared.server !== null && shared.server.startedHere;
}

export function externalStatusText() {
  const { address, port } = shared.external;

  if (address === null) {
    return "No IP address entered";
  }

  // An IPv6 address needs brackets before a port
  const name = address.includes(":") ? `[${address}]:${port}` : `${address}:${port}`;

  if (shared.server.state === "running") {
    return `The server at ${name} is running`;
  }

  if (shared.server.state === "starting") {
    return `The server at ${name} is starting`;
  }

  return `No answer from ${name}`;
}

export function showTab(name) {
  for (const button of document.querySelectorAll("nav button")) {
    button.classList.toggle("active", button.dataset.tab === name);
  }

  for (const section of document.querySelectorAll("section")) {
    section.classList.toggle("active", section.id === name);
  }
}

// Error reasons start in lowercase, since they often come after something else
export function capitalized(text) {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

export function stepTime() {
  return new Promise((resolve) => setTimeout(resolve, STEP_TIME));
}
