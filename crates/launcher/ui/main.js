const { invoke } = window.__TAURI__.core;
const launcherWindow = window.__TAURI__.window.getCurrentWindow();

const gameButton = document.getElementById("game-button");
const browseButton = document.getElementById("browse");
const clientDot = document.getElementById("client-dot");
const clientState = document.getElementById("client-state");
const clientFolder = document.getElementById("client-folder");
const clientMessage = document.getElementById("client-message");

// How each state from client.rs is shown
const CLIENT_STATES = {
  notSelected: { text: "Not selected", dot: "warning", button: "Select Client" },
  notPatched: { text: "Not patched", dot: "warning", button: "Patch Client" },
  patched: { text: "Patched", dot: "good", button: "Start Game" },
  invalid: { text: "Not supported", dot: "bad", button: "Select Client" },
};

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

  // Patching and starting the game aren't connected yet
  gameButton.disabled = shown.button !== "Select Client";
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

for (const button of document.querySelectorAll("nav button")) {
  button.addEventListener("click", () => showTab(button.dataset.tab));
}

document.getElementById("minimize").addEventListener("click", () => launcherWindow.minimize());
document.getElementById("close").addEventListener("click", () => launcherWindow.close());
browseButton.addEventListener("click", chooseClient);
gameButton.addEventListener("click", chooseClient);

loadClient();
