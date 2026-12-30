const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const launcherWindow = window.__TAURI__.window.getCurrentWindow();

const gameButton = document.getElementById("game-button");
const browseButton = document.getElementById("browse");
const clientDot = document.getElementById("client-dot");
const clientState = document.getElementById("client-state");
const clientFolder = document.getElementById("client-folder");
const clientMessage = document.getElementById("client-message");
const serverButton = document.getElementById("server-button");
const serverTab = document.getElementById("server-tab");
const serverDot = document.getElementById("server-dot");
const serverStateText = document.getElementById("server-state");
const serverOnline = document.getElementById("server-online");
const serverMessage = document.getElementById("server-message");
const serverLog = document.getElementById("server-log");
const closeDialog = document.getElementById("close-dialog");
const closeText = document.getElementById("close-text");
const closeConfirm = document.getElementById("close-confirm");
const restoreButton = document.getElementById("restore");
const clientDialog = document.getElementById("client-dialog");
const clientDialogTitle = document.getElementById("client-dialog-title");
const clientDetails = document.getElementById("client-details");
const clientDetailsFolder = document.getElementById("client-details-folder");
const clientDetailsFiles = document.getElementById("client-details-files");
const clientDetailsFirewall = document.getElementById("client-details-firewall");
const clientDetailsServer = document.getElementById("client-details-server");
const clientWarning = document.getElementById("client-warning");
const clientProgress = document.getElementById("client-progress");
const clientBar = document.getElementById("client-bar");
const clientStep = document.getElementById("client-step");
const clientNotes = document.getElementById("client-notes");
const clientDialogClose = document.getElementById("client-dialog-close");
const clientDialogConfirm = document.getElementById("client-dialog-confirm");

// The least time each step is shown for, since most finish too fast to read
const STEP_TIME = 600;

const STATUS_INTERVAL = 1000;
const MAX_LOG_LINES = 1000;

// How each state from client.rs is shown
const CLIENT_STATES = {
  notSelected: { text: "Not selected", dot: "warning", button: "Select Client" },
  notPatched: { text: "Not patched", dot: "warning", button: "Patch Client" },
  patchedElsewhere: { text: "Patched for another server", dot: "warning", button: "Patch Client" },
  patched: { text: "Patched", dot: "good", button: "Start Game" },
  invalid: { text: "Not supported", dot: "bad", button: "Select Client" },
};

// How each state from server.rs is shown
const SERVER_STATES = {
  off: { text: "Off", dot: "", message: "" },
  starting: { text: "Starting", dot: "warning", message: "The first start takes longer..." },
  running: { text: "Running", dot: "good", message: "" },
  failed: { text: "Stopped", dot: "bad", message: "The server stopped unexpectedly. Check the log for the error" },
};

// How each state is shown beside the Server tab's title
const SERVER_ONLINE = {
  off: { text: "Offline", badge: "bad" },
  starting: { text: "Starting", badge: "" },
  running: { text: "Online", badge: "good" },
  failed: { text: "Offline", badge: "bad" },
};

// What the client dialog shows, and the command it runs
const CLIENT_ACTIONS = {
  patch: {
    title: "Patch Client",
    files: "Six files are changed. The originals are saved as .original",
    firewall: "Two rules block the client's external connections. Requires administrator permission",
    server: "Restarts if its certificates change",
    warning: "A patched client can't connect to the official EVE servers. Use a separate copy of the client.",
    button: "Patch Client",
    command: "patch_client",
    running: "Patching Client",
    done: "Client Patched",
    result: "The client is ready to connect to this server",
    failed: "Patching Failed",
  },
  restore: {
    title: "Restore Client",
    files: "The original files are restored",
    firewall: "The two rules are removed. Requires administrator permission",
    server: "Not changed",
    warning:
      "A restored client can connect to the official EVE servers. " +
      "It can't connect to this server until it's patched again.",
    button: "Restore Client",
    command: "restore_client",
    running: "Restoring Client",
    done: "Client Restored",
    result: "The original files are restored, and external connections are no longer blocked by the patch",
    failed: "Restoring Failed",
  },
};

// The last state from client.rs, which decides what the game button does
let lastClientState = null;

// Set while the game is starting or a client folder is being chosen
let gameButtonBusy = false;

// Null until the first status arrives
let serverRunning = null;

let clientAction = null;

// Set while the client is being patched or restored
let clientBusy = false;

// Finishes once every step so far has been shown
let stepsShown = Promise.resolve();

let serverStartedHere = false;

// Set while the server is being started or stopped, when a status could be out of date
let serverBusy = false;

function showTab(name) {
  for (const button of document.querySelectorAll("nav button")) {
    button.classList.toggle("active", button.dataset.tab === name);
  }

  for (const section of document.querySelectorAll("section")) {
    section.classList.toggle("active", section.id === name);
  }
}

function showClient(status) {
  const shown = CLIENT_STATES[status.state];

  clientDot.className = `dot ${shown.dot}`;
  clientState.textContent = shown.text;
  clientFolder.textContent = status.folder || "Not selected";
  clientMessage.textContent = status.message;

  restoreButton.disabled = status.state !== "patched" && status.state !== "patchedElsewhere";
  lastClientState = status.state;
  updateGameButton();
}

function updateGameButton() {
  if (gameButtonBusy || lastClientState === null || serverRunning === null) {
    return;
  }

  gameButton.classList.remove("loading");

  const needsServer = lastClientState === "patched" && !serverRunning;

  gameButton.textContent = needsServer
    ? "Waiting For Server..."
    : CLIENT_STATES[lastClientState].button;

  // The client can be patched while an external server is enabled, but not started
  const cantJoin = lastClientState === "patched" && externalServer.enabled;

  gameButton.disabled = needsServer || cantJoin;
  gameButton.title = cantJoin ? "Joining an external server isn't implemented" : "";
}

function showError(error) {
  clientDot.className = "dot bad";
  clientState.textContent = "Error";
  clientMessage.textContent = error;

  if (lastClientState === null) {
    gameButton.classList.remove("loading");
    gameButton.textContent = "Start Game";
  }
}

async function loadClient() {
  try {
    showClient(await invoke("client_status"));
  } catch (error) {
    showError(error);
  }
}

async function chooseClient() {
  gameButtonBusy = true;
  browseButton.disabled = true;
  gameButton.disabled = true;

  try {
    const status = await invoke("choose_client");

    if (status === null) {
      await loadClient();
    } else {
      showClient(status);
    }
  } catch (error) {
    // The saved folder hasn't changed, so its state is shown with the error under it
    await loadClient();
    clientMessage.textContent = error;
    showTab("settings");
  }

  browseButton.disabled = false;
  gameButtonBusy = false;
  updateGameButton();
}

function pressGameButton() {
  if (lastClientState === "patched") {
    startGame();
  } else if (lastClientState === "notPatched" || lastClientState === "patchedElsewhere") {
    openClientDialog(CLIENT_ACTIONS.patch);
  } else {
    chooseClient();
  }
}

async function startGame() {
  gameButtonBusy = true;
  browseButton.disabled = true;
  restoreButton.disabled = true;
  gameButton.disabled = true;
  gameButton.textContent = "Starting...";

  try {
    await invoke("start_game");
  } catch (error) {
    showGameError(error);
  }

  // The client may have changed since the last check, which would be why it didn't start
  await loadClient();
  browseButton.disabled = false;
  gameButtonBusy = false;
  updateGameButton();
}

function showGameError(error) {
  clientDialogTitle.textContent = "Couldn't Start the Game";
  clientDetails.hidden = true;
  clientProgress.hidden = false;
  clientProgress.className = "failed";
  clientBar.style.width = "100%";
  clientStep.textContent = capitalized(error);
  clientNotes.replaceChildren();
  clientDialogConfirm.hidden = true;
  clientDialogClose.textContent = "Close";
  clientDialog.showModal();
}

// Error reasons start in lowercase, since they often come after something else
function capitalized(text) {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

function openClientDialog(action) {
  clientAction = action;
  clientDialogTitle.textContent = action.title;
  clientDetailsFolder.textContent = clientFolder.textContent;
  clientDetailsFiles.textContent = action.files;
  clientDetailsFirewall.textContent = action.firewall;
  clientDetailsServer.textContent = action.server;
  clientWarning.textContent = action.warning;
  clientDialogConfirm.textContent = action.button;
  clientDialogConfirm.hidden = false;
  clientDialogClose.textContent = "Cancel";
  clientDetails.hidden = false;
  clientProgress.hidden = true;
  clientDialog.showModal();
}

async function runClientAction() {
  clientBusy = true;
  clientDialogClose.hidden = true;
  clientDialogConfirm.hidden = true;
  clientDialogTitle.textContent = clientAction.running;
  
  clientDetails.hidden = true;
  
  clientProgress.hidden = false;
  clientProgress.className = "running";
  
  clientBar.style.width = "0";
  clientStep.replaceChildren();
  clientNotes.replaceChildren();

  let notes = [];
  let failure = null;

  try {
    notes = await invoke(clientAction.command);
    queueStep({ percent: 95, text: "Checking the result" });
  } catch (error) {
    failure = error;
  }

  await loadClient();
  await stepsShown;

  if (failure === null) {
    clientProgress.className = "done";
    clientBar.style.width = "100%";
    clientDialogTitle.textContent = clientAction.done;
    clientStep.textContent = clientAction.result;
    showNotes(notes);
  } else {
    clientProgress.className = "failed";
    clientDialogTitle.textContent = clientAction.failed;
    clientStep.textContent = capitalized(failure);
    clientDialogConfirm.textContent = "Try Again";
    clientDialogConfirm.hidden = false;
  }

  clientDialogClose.textContent = "Close";
  clientDialogClose.hidden = false;
  clientDialogClose.focus();
  
  clientBusy = false;
}

function queueStep(step) {
  stepsShown = stepsShown.then(() => showStep(step));
}

async function showStep(step) {
  const line = document.createElement("div");
  line.textContent = step.text;
  clientStep.replaceChildren(line);
  clientBar.style.width = `${step.percent}%`;

  await new Promise((resolve) => setTimeout(resolve, STEP_TIME));
}

function showNotes(notes) {
  for (const note of notes) {
    const line = document.createElement("p");
    line.textContent = note;
    clientNotes.append(line);
  }
}

function showServer(status) {
  if (externalServer.enabled) {
    showExternalServer(status);
    return;
  }

  const shown = SERVER_STATES[status.state];
  const active = status.state === "starting" || status.state === "running";
  const startedElsewhere = active && !status.startedHere;

  // Opens the log once, when the server fails
  if (status.state === "failed" && serverStateText.textContent !== shown.text) {
    showTab("server");
  }

  serverStartedHere = status.startedHere;
  showServerState(status.state);

  serverMessage.textContent = startedElsewhere
    ? "The server was started outside the launcher, so its log isn't available"
    : shown.message;

  serverButton.textContent = active ? "Stop Server" : "Start Server";
  serverButton.classList.toggle("stop", active);
  serverButton.classList.remove("loading");
  serverButton.title = startedElsewhere ? "The server was started outside the launcher" : "";
  serverButton.disabled = startedElsewhere;

  serverRunning = status.state === "running";
  
  updateGameButton();
}

function showServerState(state) {
  const shown = SERVER_STATES[state];
  const online = SERVER_ONLINE[state];

  serverDot.className = `dot ${shown.dot}`;
  serverStateText.textContent = shown.text;

  serverOnline.className = `badge ${online.badge}`;
  serverOnline.textContent = online.text;

  for (const name of Object.keys(SERVER_STATES)) {
    serverTab.classList.toggle(name, name === state);
  }
}

function showServerError(error) {
  serverDot.className = "dot bad";
  serverStateText.textContent = "Error";
  serverOnline.className = "badge bad";
  serverOnline.textContent = "Error";
  serverMessage.textContent = error;

  if (serverRunning === null) {
    serverButton.classList.remove("loading");
    serverButton.textContent = "Start Server";
    serverRunning = false;
    updateGameButton();
  }
}

async function watchServer() {
  if (!serverBusy) {
    try {
      const status = await invoke("server_status");

      // The button may have been pressed while waiting for the answer
      if (!serverBusy) {
        showServer(status);
      }
    } catch (error) {
      showServerError(error);
    }
  }

  setTimeout(watchServer, STATUS_INTERVAL);
}

async function startOrStopServer() {
  serverBusy = true;
  serverButton.disabled = true;
  externalEnabled.disabled = true;

  try {
    if (serverStartedHere) {
      await invoke("stop_server");
    } else {
      serverLog.replaceChildren();
      await invoke("start_server");
    }

    showServer(await invoke("server_status"));
  } catch (error) {
    addLogLine(error);
    showTab("server");
    serverButton.disabled = false;
  }

  externalEnabled.disabled = false;
  serverBusy = false;
}

function addLogLine(text) {
  // Only follows the newest line if the log was already scrolled to the end
  const distanceFromEnd = serverLog.scrollHeight - serverLog.scrollTop - serverLog.clientHeight;
  const follow = distanceFromEnd < 40;

  const line = document.createElement("div");
  line.textContent = text;
  serverLog.append(line);

  if (serverLog.childElementCount > MAX_LOG_LINES) {
    serverLog.firstElementChild.remove();
  }

  if (follow) {
    serverLog.scrollTop = serverLog.scrollHeight;
  }
}

for (const button of document.querySelectorAll("nav button")) {
  button.addEventListener("click", () => showTab(button.dataset.tab));
}

// Every way of closing the window comes through here, including Alt+F4
launcherWindow.onCloseRequested((event) => {
  event.preventDefault();

  // Closing while patching could leave the client half patched
  if (clientBusy || closeDialog.open) {
    return;
  }

  closeText.textContent = serverStartedHere
    ? "The server is running. Closing the launcher stops it and disconnects all players."
    : "Minimizing keeps the launcher available in the system tray.";

  closeConfirm.textContent = serverStartedHere ? "Stop Server and Close" : "Close";
  
  closeDialog.returnValue = "";
  closeDialog.showModal();
});

closeDialog.addEventListener("close", async () => {
  if (closeDialog.returnValue === "close") {
    launcherWindow.destroy();
  }

  if (closeDialog.returnValue === "tray") {
    try {
      await invoke("hide_to_tray");
    } catch (error) {
      // The taskbar still works if the tray doesn't
      addLogLine(error);
      launcherWindow.minimize();
    }
  }
});

document.getElementById("minimize").addEventListener("click", () => launcherWindow.minimize());
document.getElementById("close").addEventListener("click", () => launcherWindow.close());

browseButton.addEventListener("click", chooseClient);

gameButton.addEventListener("click", pressGameButton);

restoreButton.addEventListener("click", () => openClientDialog(CLIENT_ACTIONS.restore));

clientDialogConfirm.addEventListener("click", runClientAction);

serverButton.addEventListener("click", startOrStopServer);

listen("server-log", (event) => addLogLine(event.payload));
listen("client-step", (event) => queueStep(event.payload));

// Escape closes a dialog, which would hide the progress
clientDialog.addEventListener("keydown", (event) => {
  if (clientBusy && event.key === "Escape") {
    event.preventDefault();
  }
});

loadClient();

// The external server's settings decide which server is shown
loadExternalServer().then(watchServer);
