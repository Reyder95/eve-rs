// The Home tab: the statuses, the server button and the game button.

import {
  changed,
  checkServer,
  invoke,
  loadClient,
  onChange,
  serverStartedHere,
  shared,
  showTab,
} from "../bridge.js";

import { openPatchDialog, showGameError } from "../dialogs/client.js";
import { addLogLine, clearLog } from "./server.js";
import { chooseClient } from "./settings.js";

const serverDot = document.getElementById("server-dot");
const serverState = document.getElementById("server-state");
const serverButton = document.getElementById("server-button");
const clientDot = document.getElementById("client-dot");
const clientState = document.getElementById("client-state");
const gameButton = document.getElementById("game-button");

// How each state from server.rs is shown
const SERVER_STATES = {
  off: { text: "Off", dot: "" },
  starting: { text: "Starting", dot: "warning" },
  running: { text: "Running", dot: "good" },
  failed: { text: "Stopped", dot: "bad" },
};

// How each state from client.rs is shown
const CLIENT_STATES = {
  notSelected: { text: "Not selected", dot: "warning", button: "Select Client" },
  notPatched: { text: "Not patched", dot: "warning", button: "Patch Client" },
  patchedElsewhere: { text: "Patched for another server", dot: "warning", button: "Patch Client" },
  patched: { text: "Patched", dot: "good", button: "Start Game" },
  invalid: { text: "Not supported", dot: "bad", button: "Select Client" },
};

function showHome() {
  showStatus(serverDot, serverState, SERVER_STATES, shared.server, shared.serverError);
  showStatus(clientDot, clientState, CLIENT_STATES, shared.client, shared.clientError);
  showServerButton();
  showGameButton();
}

function showStatus(dot, text, states, status, error) {
  if (error !== null) {
    dot.className = "dot bad";
    text.textContent = "Error";
    return;
  }

  if (status !== null) {
    dot.className = `dot ${states[status.state].dot}`;
    text.textContent = states[status.state].text;
  }
}

function showServerButton() {
  if (shared.server === null) {
    if (shared.serverError !== null) {
      serverButton.classList.remove("loading");
      serverButton.textContent = "Start Server";
    }

    return;
  }

  serverButton.classList.remove("loading");
  serverButton.classList.toggle("stop", serverActive());
  serverButton.disabled = shared.serverBusy || shared.external.enabled;
  serverButton.title = "";

  if (shared.external.enabled) {
    serverButton.textContent = "Start Server";
    serverButton.title = "An external server is enabled in Settings";
  } else if (serverStartedHere()) {
    serverButton.textContent = "Stop Server";
  } else if (serverActive()) {
    serverButton.textContent = "Force Stop Server";
    serverButton.title = "The server was started outside the launcher";
  } else {
    serverButton.textContent = "Start Server";
  }
}

// Whether the server on this computer is on, wherever it was started
function serverActive() {
  const { state } = shared.server;
  return !shared.external.enabled && (state === "starting" || state === "running");
}

function showGameButton() {
  const starting = shared.gamesStarting > 0;

  if (starting) {
    gameButton.textContent = "Starting...";
  }

  if (starting || shared.choosingClient) {
    gameButton.disabled = true;
    return;
  }

  if (shared.client === null) {
    if (shared.clientError !== null) {
      gameButton.classList.remove("loading");
      gameButton.textContent = "Start Game";
    }

    return;
  }

  // Still loading until the server's first status or error arrives
  if (shared.server === null && shared.serverError === null) {
    return;
  }

  const patched = shared.client.state === "patched";
  const serverRunning = shared.server !== null && shared.server.state === "running";
  const needsServer = patched && !serverRunning;

  // The client can be patched while an external server is enabled, but not started
  const cantJoin = patched && shared.external.enabled;

  gameButton.classList.remove("loading");
  gameButton.textContent = needsServer
    ? "Waiting For Server..."
    : CLIENT_STATES[shared.client.state].button;

  gameButton.disabled = needsServer || cantJoin;
  gameButton.title = cantJoin ? "Joining an external server isn't implemented" : "";
}

async function startOrStopServer() {
  shared.serverBusy = true;
  changed();

  try {
    if (serverStartedHere()) {
      await invoke("stop_server");
    } else if (serverActive()) {
      await invoke("force_stop_server");
    } else {
      clearLog();
      await invoke("start_server");
    }

    await checkServer();
  } catch (error) {
    addLogLine(error);
    showTab("server");
  }

  shared.serverBusy = false;
  changed();
}

function pressGameButton() {
  const { state } = shared.client;

  if (state === "patched") {
    playGame("start_game", {}, null);
  } else if (state === "notPatched" || state === "patchedElsewhere") {
    openPatchDialog();
  } else {
    chooseClient();
  }
}

// `command` is what starts the game: at the login screen, or as a character. Several can start at
// the same time, and `name` tells their errors apart
export async function playGame(command, values, name) {
  shared.gamesStarting += 1;
  changed();

  try {
    await invoke(command, values);
  } catch (error) {
    showGameError(error, name);
  }

  // The client may have changed since the last check, which would be why it didn't start. The
  // check is slow, so only the last one to finish does it
  if (shared.gamesStarting === 1) {
    await loadClient();
  }

  shared.gamesStarting -= 1;
  changed();
}

onChange(showHome);

serverButton.addEventListener("click", startOrStopServer);
gameButton.addEventListener("click", pressGameButton);
