// The popup for patching and restoring the client. It also shows why the game couldn't start.

import { capitalized, invoke, listen, loadClient, shared, stepTime } from "../bridge.js";

const dialog = document.getElementById("client-dialog");
const title = document.getElementById("client-dialog-title");
const closeButton = document.getElementById("client-dialog-close");
const confirmButton = document.getElementById("client-dialog-confirm");

const details = document.getElementById("client-details");
const detailsFolder = document.getElementById("client-details-folder");
const detailsFiles = document.getElementById("client-details-files");
const detailsFirewall = document.getElementById("client-details-firewall");
const detailsServer = document.getElementById("client-details-server");
const warning = document.getElementById("client-warning");

const progress = document.getElementById("client-progress");
const bar = document.getElementById("client-bar");
const stepText = document.getElementById("client-step");
const notesList = document.getElementById("client-notes");

// What the dialog shows for each action, and the command it runs
const PATCH = {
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
};

const RESTORE = {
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
};

let action = null;

// Finishes once every step so far has been shown
let stepsShown = Promise.resolve();

export function openPatchDialog() {
  openDialog(PATCH);
}

export function openRestoreDialog() {
  openDialog(RESTORE);
}

function openDialog(newAction) {
  action = newAction;

  title.textContent = action.title;
  detailsFolder.textContent = shared.client.folder;
  detailsFiles.textContent = action.files;
  detailsFirewall.textContent = action.firewall;
  detailsServer.textContent = action.server;
  warning.textContent = action.warning;

  confirmButton.textContent = action.button;
  confirmButton.hidden = false;
  closeButton.textContent = "Cancel";

  details.hidden = false;
  progress.hidden = true;
  dialog.showModal();
}

// The errors being shown, one for each client that didn't start
let gameErrors = [];

// `name` is the character that couldn't be started, or null for the login screen
export function showGameError(error, name) {
  if (!dialog.open) {
    gameErrors = [];
  }

  gameErrors.push(name === null ? capitalized(error) : `${name}: ${error}`);

  title.textContent = "Couldn't Start the Game";
  confirmButton.hidden = true;
  closeButton.textContent = "Close";

  showProgress("failed", "100%");
  stepText.textContent = gameErrors.join("\n");

  if (!dialog.open) {
    dialog.showModal();
  }
}

// Shows the progress bar in place of the details
function showProgress(state, width) {
  details.hidden = true;
  progress.hidden = false;
  progress.className = state;

  bar.style.width = width;
  stepText.replaceChildren();
  notesList.replaceChildren();
}

async function runAction() {
  shared.patching = true;

  title.textContent = action.running;
  closeButton.hidden = true;
  confirmButton.hidden = true;
  showProgress("running", "0");

  let notes = [];
  let failure = null;

  try {
    notes = await invoke(action.command);
    queueStep({ percent: 95, text: "Checking the result" });
  } catch (error) {
    failure = error;
  }

  await loadClient();
  await stepsShown;

  if (failure === null) {
    showDone(notes);
  } else {
    showFailed(failure);
  }

  closeButton.textContent = "Close";
  closeButton.hidden = false;
  closeButton.focus();

  shared.patching = false;
}

function showDone(notes) {
  progress.className = "done";
  bar.style.width = "100%";
  title.textContent = action.done;
  stepText.textContent = action.result;

  for (const note of notes) {
    const line = document.createElement("p");
    line.textContent = note;
    notesList.append(line);
  }
}

function showFailed(failure) {
  progress.className = "failed";
  title.textContent = action.failed;
  stepText.textContent = capitalized(failure);
  confirmButton.textContent = "Try Again";
  confirmButton.hidden = false;
}

function queueStep(step) {
  stepsShown = stepsShown.then(() => showStep(step));
}

async function showStep(step) {
  const line = document.createElement("div");
  line.textContent = step.text;
  stepText.replaceChildren(line);
  bar.style.width = `${step.percent}%`;

  await stepTime();
}

confirmButton.addEventListener("click", runAction);

// Escape closes a dialog, which would hide the progress
dialog.addEventListener("keydown", (event) => {
  if (shared.patching && event.key === "Escape") {
    event.preventDefault();
  }
});

listen("client-step", (event) => queueStep(event.payload));
