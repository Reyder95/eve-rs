// The popup that asks whether to close the launcher or minimize it to the system tray.

import { invoke, launcherWindow, serverStartedHere, shared } from "../bridge.js";
import { addLogLine } from "../tabs/server.js";

const dialog = document.getElementById("close-dialog");
const text = document.getElementById("close-text");
const confirmButton = document.getElementById("close-confirm");

async function minimizeToTray() {
  try {
    await invoke("hide_to_tray");
  } catch (error) {
    // The taskbar still works if the tray doesn't
    addLogLine(error);
    launcherWindow.minimize();
  }
}

// Every way of closing the window comes through here, including Alt+F4
launcherWindow.onCloseRequested((event) => {
  event.preventDefault();

  // Closing while patching could leave the client half patched
  if (shared.patching || dialog.open) {
    return;
  }

  if (serverStartedHere()) {
    text.textContent = "The server is running. Closing the launcher stops it and disconnects all players.";
    confirmButton.textContent = "Stop Server and Close";
  } else {
    text.textContent = "Minimizing keeps the launcher available in the system tray.";
    confirmButton.textContent = "Close";
  }

  dialog.returnValue = "";
  dialog.showModal();
});

dialog.addEventListener("close", () => {
  if (dialog.returnValue === "close") {
    launcherWindow.destroy();
  }

  if (dialog.returnValue === "tray") {
    minimizeToTray();
  }
});
