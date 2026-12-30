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
const serverMessage = document.getElementById("server-message");
const serverLog = document.getElementById("server-log");
const closeDialog = document.getElementById("close-dialog");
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
  off: { text: "Off", dot: "", message: "The server is off" },
  starting: { text: "Starting", dot: "warning", message: "The server is starting. The first start takes longer..." },
  running: { text: "Running", dot: "good", message: "The server is running" },
  failed: { text: "Stopped", dot: "bad", message: "The server stopped unexpectedly. Check the log for the error" },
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

  gameButton.textContent = shown.button;

  // Starting the game isn't connected yet
  gameButton.disabled = status.state === "patched";
  restoreButton.disabled = status.state !== "patched" && status.state !== "patchedElsewhere";
  lastClientState = status.state;
}

function showError(error) {
  clientDot.className = "dot bad";
  clientState.textContent = "Error";
  clientMessage.textContent = error;
}

async function loadClient() {
  try {
    showClient(await invoke("client_status"));
  } catch (error) {
    showError(error);
  }
}

async function chooseClient() {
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
}

function pressGameButton() {
  if (lastClientState === "notPatched" || lastClientState === "patchedElsewhere") {
    openClientDialog(CLIENT_ACTIONS.patch);
  } else {
    chooseClient();
  }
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
    clientStep.textContent = failure.charAt(0).toUpperCase() + failure.slice(1);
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
  const shown = SERVER_STATES[status.state];
  const active = status.state === "starting" || status.state === "running";
  const startedElsewhere = active && !status.startedHere;

  // Opens the log once, when the server fails
  if (status.state === "failed" && serverStateText.textContent !== shown.text) {
    showTab("server");
  }

  serverStartedHere = status.startedHere;
  serverDot.className = `dot ${shown.dot}`;

  for (const state of Object.keys(SERVER_STATES)) {
    serverTab.classList.toggle(state, state === status.state);
  }

  serverStateText.textContent = shown.text;
  serverMessage.textContent = startedElsewhere
    ? "The server was started outside the launcher, so its log isn't available"
    : shown.message;

  serverButton.textContent = active ? "Stop Server" : "Start Server";
  serverButton.title = startedElsewhere ? "The server was started outside the launcher" : "";
  serverButton.disabled = startedElsewhere;
}

function showServerError(error) {
  serverDot.className = "dot bad";
  serverStateText.textContent = "Error";
  serverMessage.textContent = error;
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
  // Closing now could leave the client half patched
  if (clientBusy) {
    event.preventDefault();
    return;
  }

  if (serverStartedHere) {
    event.preventDefault();

    if (!closeDialog.open) {
      closeDialog.returnValue = "";
      closeDialog.showModal();
    }
  }
});

closeDialog.addEventListener("close", () => {
  if (closeDialog.returnValue === "close") {
    launcherWindow.destroy();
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
watchServer();
