// The Settings tab: the client folder and the external server.

import {
  capitalized,
  changed,
  checkServer,
  externalStatusText,
  invoke,
  loadClient,
  onChange,
  serverStartedHere,
  shared,
  showTab,
} from "../bridge.js";

import { openRestoreDialog } from "../dialogs/client.js";
import { askToStopServer, finishStopping } from "../dialogs/stop.js";

const clientFolder = document.getElementById("client-folder");
const clientMessage = document.getElementById("client-message");
const browseButton = document.getElementById("browse");
const restoreButton = document.getElementById("restore");

const externalEnabled = document.getElementById("external-enabled");
const externalAddress = document.getElementById("external-address");
const externalPort = document.getElementById("external-port");
const externalMessage = document.getElementById("external-message");

function showSettings() {
  showClientFolder();
  showExternalStatus();
}

// Client folder

function showClientFolder() {
  const starting = shared.gamesStarting > 0;

  if (shared.client !== null) {
    const { folder, state, message } = shared.client;
    const canRestore = state === "patched" || state === "patchedElsewhere";

    clientFolder.textContent = folder || "Not selected";
    clientMessage.textContent = message;
    restoreButton.disabled = starting || !canRestore;
  }

  if (shared.clientError !== null) {
    clientMessage.textContent = shared.clientError;
  }

  browseButton.disabled = starting || shared.choosingClient;
}

export async function chooseClient() {
  shared.choosingClient = true;
  changed();

  try {
    const status = await invoke("choose_client");

    if (status === null) {
      await loadClient();
    } else {
      shared.client = status;
      shared.clientError = null;
    }
  } catch (error) {
    // The saved folder hasn't changed, so its state is shown with the error under it
    await loadClient();

    if (shared.client !== null) {
      shared.client.message = error;
    }

    showTab("settings");
  }

  shared.choosingClient = false;
  changed();
}

// External server

// Set once the settings are loaded, since they can't be changed before that
let externalLoaded = false;

// Set while a setting couldn't be saved, so the status doesn't replace the error
let externalError = false;

// Finishes once every change so far is saved, so two changes can't overwrite each other
let externalSaved = Promise.resolve();

export async function loadExternalServer() {
  try {
    shared.external = await invoke("external_server");
    externalLoaded = true;
    showExternalSettings();
  } catch (error) {
    showExternalError(error);
  }
}

// Only called after a change, since it replaces what's typed in the fields
function showExternalSettings() {
  const { enabled, address, port } = shared.external;

  externalEnabled.checked = enabled;
  externalEnabled.disabled = false;

  externalAddress.value = address || "";
  externalAddress.disabled = !enabled;

  externalPort.value = port;
  externalPort.disabled = !enabled;
}

function showExternalStatus() {
  externalEnabled.disabled = !externalLoaded || shared.serverBusy;

  if (!shared.external.enabled || externalError) {
    return;
  }

  if (shared.server !== null && shared.serverError === null) {
    showExternalMessage(externalStatusText());
  }
}

function showExternalMessage(text) {
  externalError = false;
  externalMessage.classList.remove("error");
  externalMessage.textContent = text;
}

function showExternalError(error) {
  externalError = true;
  externalMessage.classList.add("error");
  externalMessage.textContent = capitalized(error);
}

async function pressExternalEnabled() {
  const enabled = externalEnabled.checked;

  if (enabled && serverStartedHere()) {
    // Stays unchecked until the server has stopped, so Cancel has nothing to undo
    externalEnabled.checked = false;

    if (!(await askToStopServer())) {
      return;
    }
  }

  externalEnabled.disabled = true;

  externalSaved = externalSaved.then(async () => {
    const error = await changeServer("enable_external_server", { enabled });

    if (error === null) {
      showExternalMessage("");
    } else {
      showExternalError(error);
    }
  });
}

// Sets the launcher to the server of a server set. Gives the error, or null if there wasn't one
export async function switchToServer(set) {
  if (set !== "local" && serverStartedHere() && !(await askToStopServer())) {
    return null;
  }

  const switched = externalSaved.then(() => changeServer("switch_server", { set }));
  externalSaved = switched;

  const error = await switched;

  if (error === null) {
    showExternalMessage("");
  }

  return error;
}

// Gives the error, or null if there wasn't one
async function changeServer(command, values) {
  shared.serverBusy = true;
  changed();

  let external = shared.external;
  let failure = null;

  try {
    external = await invoke(command, values);
  } catch (error) {
    failure = error;
  }

  await finishStopping();

  // Also resets the checkbox if the change wasn't saved
  shared.external = external;
  showExternalSettings();
  await checkServer();

  shared.serverBusy = false;
  changed();
  return failure;
}

async function saveExternalServer() {
  try {
    shared.external = await invoke("set_external_server", {
      address: externalAddress.value,
      port: externalPort.value,
    });

    showExternalMessage("Checking...");
  } catch (error) {
    showExternalError(error);
  }

  await checkServer();
}

onChange(showSettings);

browseButton.addEventListener("click", chooseClient);
restoreButton.addEventListener("click", openRestoreDialog);
externalEnabled.addEventListener("change", pressExternalEnabled);

for (const input of [externalAddress, externalPort]) {
  input.addEventListener("change", () => {
    externalSaved = externalSaved.then(saveExternalServer);
  });
}
