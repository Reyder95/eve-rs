// The Characters tab: the server set being shown, and switching between its accounts and groups.
// The lists themselves are in characters/.
//
// The dropdown only changes which server set is shown. Only the characters of the server in use
// can be played, and the switch button is what changes that server.

import { capitalized, onChange, shared } from "../bridge.js";
import { element } from "./characters/elements.js";
import {
  allSets,
  change,
  chooseSet,
  hideError,
  onSets,
  refresh,
  showError,
  shownSet,
  showSets,
} from "./characters/sets.js";
import { switchToServer } from "./settings.js";

import "./characters/accounts.js";
import "./characters/groups.js";

const tab = document.getElementById("characters");
const tabButton = document.querySelector('nav button[data-tab="characters"]');
const select = document.getElementById("set-select");
const onlineBadge = document.getElementById("set-online");
const message = document.getElementById("set-message");
const switchButton = document.getElementById("set-switch");
const addButton = document.getElementById("set-sign-in");
const newGroupButton = document.getElementById("new-group");
const moved = document.getElementById("set-moved");
const movedText = document.getElementById("set-moved-text");
const confirmButton = document.getElementById("set-confirm");
const listButtons = document.querySelectorAll(".lists button");
const accounts = document.getElementById("accounts");
const groups = document.getElementById("groups");

// Finds characters created in the game while the tab is open
const REFRESH_INTERVAL = 5000;

// "accounts" or "groups", which is still shown when the launcher opens again
const SAVED_LIST = "charactersList";
let list = localStorage.getItem(SAVED_LIST) || "accounts";

// What the dropdown's options were last built from
let listed = "";

let lastServer = "";

function show(set) {
  showDropdown(set);
  showBar(set);
  showMoved(set);
}

function showDropdown(shown) {
  const sets = allSets();
  const data = JSON.stringify(sets.map((set) => [set.id, set.name, set.inUse]));

  // Replacing the options would interrupt a choice if the list is open
  if (data !== listed) {
    listed = data;

    for (const option of Array.from(select.options)) {
      option.remove();
    }

    select.append(...sets.map(setOption));
  }

  if (select.value !== shown.id) {
    select.value = shown.id;
  }
}

function setOption(set) {
  const option = element("option", "", `${set.name} `);
  option.value = set.id;

  if (set.inUse) {
    option.append(element("span", "badge", "In Use"));
  }

  return option;
}

function showBar(set) {
  onlineBadge.hidden = !set.inUse;
  onlineBadge.className = set.online ? "badge good" : "badge bad";
  onlineBadge.textContent = set.online ? "Online" : "Offline";

  message.textContent = messageFor(set);

  switchButton.hidden = set.inUse;
  switchButton.disabled = shared.serverBusy || shared.gamesStarting > 0;

  addButton.hidden = !set.inUse || list !== "accounts";
  newGroupButton.hidden = list !== "groups";
}

function messageFor(set) {
  if (set.problem !== null) {
    return capitalized(set.problem);
  }

  if (set.external && set.online) {
    return "Joining an external server isn't implemented";
  }

  return "";
}

function showMoved(set) {
  moved.hidden = set.newAddress === null;

  if (set.newAddress !== null) {
    movedText.textContent = `${set.name} → ${set.newAddress}`;
  }
}

// Switches between the Accounts and Groups lists
function showList(name) {
  list = name;
  localStorage.setItem(SAVED_LIST, name);

  for (const button of listButtons) {
    const isShown = button.dataset.list === name;
    button.classList.toggle("active", isShown);
    button.setAttribute("aria-selected", String(isShown));
  }

  accounts.hidden = name !== "accounts";
  groups.hidden = name !== "groups";
  showSets();
}

function confirmAddress() {
  const set = shownSet();
  change("confirm_address", { set: set.id, address: set.newAddress });
}

async function pressSwitch() {
  hideError();
  const error = await switchToServer(shownSet().id);

  if (error !== null) {
    showError(error);
  }

  await refresh();
}

// Called every second, but the sets are only loaded again when the server changed
function serverChanged() {
  showSets();

  const state = shared.server === null ? null : shared.server.state;
  const server = JSON.stringify([state, shared.external]);

  if (server !== lastServer) {
    lastServer = server;
    refresh();
  }
}

async function watchCharacters() {
  const running = shared.server !== null && shared.server.state === "running";

  if (running && tab.classList.contains("active")) {
    await refresh();
  }

  setTimeout(watchCharacters, REFRESH_INTERVAL);
}

onSets(show);
onChange(serverChanged);
showList(list);
watchCharacters();

for (const button of listButtons) {
  button.addEventListener("click", () => showList(button.dataset.list));
}

// The tab always opens on the server in use
tabButton.addEventListener("click", () => {
  chooseSet(null);
  refresh();
});

select.addEventListener("change", () => chooseSet(select.value));
switchButton.addEventListener("click", pressSwitch);
confirmButton.addEventListener("click", confirmAddress);
