// Starts the page. Each tab is in tabs/, each popup is in dialogs/, and bridge.js is what they share.

import { launcherWindow, loadClient, showTab, watchServer } from "./bridge.js";
import { loadExternalServer } from "./tabs/settings.js";

import "./tabs/home.js";
import "./tabs/characters.js";
import "./tabs/server.js";
import "./dialogs/close.js";

for (const button of document.querySelectorAll("nav button")) {
  button.addEventListener("click", () => showTab(button.dataset.tab));
}

document.getElementById("minimize").addEventListener("click", () => launcherWindow.minimize());
document.getElementById("close").addEventListener("click", () => launcherWindow.close());

loadClient();

// The external server's settings decide which server is shown
loadExternalServer().then(watchServer);
