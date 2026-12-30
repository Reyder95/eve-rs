// The External Server settings. When it's enabled, the server's status is the external server's.

const externalEnabled = document.getElementById("external-enabled");
const externalAddress = document.getElementById("external-address");
const externalPort = document.getElementById("external-port");
const externalMessage = document.getElementById("external-message");
const stopDialog = document.getElementById("stop-dialog");
const stopQuestion = document.getElementById("stop-question");
const stopProgress = document.getElementById("stop-progress");
const stopConfirm = document.getElementById("stop-confirm");

// The saved settings, from external.rs
let externalServer = { enabled: false, address: null, port: 26002 };

// Set while a setting couldn't be saved, so the status doesn't replace the error
let externalError = false;

// Finishes once every change so far is saved, so two changes can't overwrite each other
let externalSaved = Promise.resolve();

// Finishes once "Stopping Server..." has been shown long enough to read
let stopShown = Promise.resolve();

async function loadExternalServer() {
  try {
    externalServer = await invoke("external_server");
    showExternalSettings();
  } catch (error) {
    showExternalError(error);
  }
}

function showExternalSettings() {
  externalEnabled.checked = externalServer.enabled;
  externalEnabled.disabled = false;

  externalAddress.value = externalServer.address || "";
  externalAddress.disabled = !externalServer.enabled;

  externalPort.value = externalServer.port;
  externalPort.disabled = !externalServer.enabled;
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

function externalName() {
  // An IPv6 address needs brackets before a port
  const address = externalServer.address.includes(":")
    ? `[${externalServer.address}]`
    : externalServer.address;

  return `${address}:${externalServer.port}`;
}

function externalStatusText(state) {
  if (externalServer.address === null) {
    return "No IP address entered";
  }

  if (state === "running") {
    return `The server at ${externalName()} is running`;
  }

  if (state === "starting") {
    return `The server at ${externalName()} is starting`;
  }

  return `No answer from ${externalName()}`;
}

function showExternalServer(status) {
  const text = externalStatusText(status.state);

  serverStartedHere = false;
  showServerState(status.state);
  serverMessage.textContent = `${text}. The log isn't available for an external server`;

  if (!externalError) {
    showExternalMessage(text);
  }

  serverButton.textContent = "Start Server";
  serverButton.classList.remove("stop", "loading");
  serverButton.title = "An external server is enabled in Settings";
  serverButton.disabled = true;

  serverRunning = status.state === "running";
  updateGameButton();
}

function askToStopServer() {
  // Stays unchecked until the server has stopped, so Cancel has nothing to undo
  externalEnabled.checked = false;

  stopQuestion.hidden = false;
  stopProgress.hidden = true;
  stopDialog.showModal();
}

function stopServerForExternal() {
  stopQuestion.hidden = true;
  stopProgress.hidden = false;
  stopShown = new Promise((resolve) => setTimeout(resolve, STEP_TIME));

  changeExternalEnabled(true);
}

function changeExternalEnabled(enabled) {
  externalEnabled.disabled = true;
  externalSaved = externalSaved.then(() => enableExternalServer(enabled));
}

async function enableExternalServer(enabled) {
  serverBusy = true;
  serverButton.disabled = true;

  try {
    externalServer = await invoke("enable_external_server", { enabled });
    showExternalMessage("");
  } catch (error) {
    showExternalError(error);
  }

  await stopShown;
  stopDialog.close();

  // Also resets the checkbox if the change wasn't saved
  showExternalSettings();
  await checkServer();
}

async function saveExternalServer() {
  serverBusy = true;

  try {
    externalServer = await invoke("set_external_server", {
      address: externalAddress.value,
      port: externalPort.value,
    });

    showExternalMessage("Checking...");
  } catch (error) {
    showExternalError(error);
  }

  await checkServer();
}

async function checkServer() {
  try {
    showServer(await invoke("server_status"));
  } catch (error) {
    showServerError(error);
  }

  serverBusy = false;
}

externalEnabled.addEventListener("change", () => {
  if (externalEnabled.checked && serverStartedHere) {
    askToStopServer();
  } else {
    changeExternalEnabled(externalEnabled.checked);
  }
});

stopConfirm.addEventListener("click", stopServerForExternal);

// Escape closes a dialog, which would hide that the server is stopping
stopDialog.addEventListener("keydown", (event) => {
  if (!stopProgress.hidden && event.key === "Escape") {
    event.preventDefault();
  }
});

for (const input of [externalAddress, externalPort]) {
  input.addEventListener("change", () => {
    externalSaved = externalSaved.then(saveExternalServer);
  });
}
