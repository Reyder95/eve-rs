// The Characters tab: the characters on each server, signing in, and starting the game as one.
//
// The dropdown only changes which server set is shown. Only the characters of the server in use
// can be played, and the switch button is what changes that server.

import { capitalized, invoke, onChange, shared } from "../bridge.js";
import { openSignIn } from "../dialogs/sign-in.js";
import { playGame } from "./home.js";
import { switchToServer } from "./settings.js";

const tab = document.getElementById("characters");
const tabButton = document.querySelector('nav button[data-tab="characters"]');
const select = document.getElementById("set-select");
const onlineBadge = document.getElementById("set-online");
const message = document.getElementById("set-message");
const switchButton = document.getElementById("set-switch");
const signInButton = document.getElementById("set-sign-in");
const moved = document.getElementById("set-moved");
const movedText = document.getElementById("set-moved-text");
const confirmButton = document.getElementById("set-confirm");
const errorText = document.getElementById("set-error");
const accounts = document.getElementById("accounts");

// Finds characters created in the game while the tab is open
const REFRESH_INTERVAL = 5000;

// The server sets from view.rs, or null until the first answer
let sets = null;

// The set being shown, or null for the one in use
let shownId = null;

// The keys of the accounts Play was pressed for, until their client's window opens. From then on
// the server sets say whether they're starting
const pressed = new Set();

// The character last started for each account, which shows the loading circle. It's null for
// creating one
const lastStarted = new Map();

// The keys of the collapsed accounts, which are still collapsed when the launcher opens again
const COLLAPSED = "collapsedAccounts";
const collapsed = new Set(JSON.parse(localStorage.getItem(COLLAPSED) || "[]"));

// Counts the refreshes, so an answer that arrives after a newer one started is discarded
let lastRefresh = 0;
let newestRefresh = null;

// What the dropdown's options were last built from
let listed = "";

// What the accounts were last built from. They're only built again when it changes, since that
// would interrupt a click
let built = "";

// Finishes once the newest server sets are shown
function refresh() {
  lastRefresh += 1;
  newestRefresh = loadSets(lastRefresh);
  return newestRefresh;
}

async function loadSets(thisRefresh) {
  let newSets = sets;
  let failure = null;

  try {
    newSets = await invoke("server_sets");
  } catch (error) {
    failure = error;
  }

  if (thisRefresh !== lastRefresh) {
    await newestRefresh;
    return;
  }

  sets = newSets;

  if (failure !== null) {
    showError(failure);
  }

  show();
}

function shownSet() {
  if (sets === null) {
    return null;
  }

  const inUse = sets.find((set) => set.inUse);
  return sets.find((set) => set.id === shownId) || inUse;
}

function show() {
  const set = shownSet();

  if (set === null) {
    return;
  }

  showDropdown(set);
  showBar(set);
  showMoved(set);
  showAccounts(set);
}

function showDropdown(shown) {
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

  signInButton.hidden = !set.inUse;
  signInButton.disabled = !set.online || set.newAddress !== null;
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

// Why the set's characters can't be played, or "" if they can
function cantPlay(set) {
  if (!set.inUse) {
    return "This server isn't in use";
  }

  if (!set.online) {
    return "The server isn't online";
  }

  if (set.external) {
    return "Joining an external server isn't implemented";
  }

  if (shared.client === null || shared.client.state !== "patched") {
    return "The client isn't patched";
  }

  if (shared.choosingClient) {
    return "The client folder is being changed";
  }

  return "";
}

// Accounts

function showAccounts(set) {
  const reason = cantPlay(set);
  const data = JSON.stringify([set, reason, Array.from(pressed)]);

  if (data === built) {
    return;
  }

  built = data;

  if (set.accounts.length === 0) {
    accounts.replaceChildren(element("p", "empty", emptyText(set)));
    return;
  }

  accounts.replaceChildren(...set.accounts.map((account) => accountCard(set, account, reason)));
}

function emptyText(set) {
  return set.online ? "Add an account to see its characters" : "No characters";
}

function accountCard(set, account, reason) {
  const card = element("div", "card account");
  const head = element("div", "account-head");
  const name = element("h3", "");

  name.append(collapseButton(set, account, card));
  head.append(name);

  if (isStarting(set, account)) {
    head.append(element("span", "badge", "Starting"));
  } else if (account.loggedIn && account.inGame === null) {
    head.append(element("span", "badge good", "Selecting Character"));
  } else if (account.loggedIn) {
    // The character's own badge is hidden while the account is collapsed
    head.append(element("span", "badge good when-collapsed", "In Game"));
  }

  if (!account.signedIn) {
    head.append(element("span", "badge bad", "Signed Out"));

    const again = button("Sign In", "secondary", () => signIn(account.name));
    again.disabled = signInButton.hidden || signInButton.disabled;
    head.append(again);
  }

  head.append(button("Remove", "secondary", () => signOut(set, account)));
  card.append(head);

  for (const character of account.characters) {
    card.append(characterRow(set, account, character, reason));
  }

  if (account.characters.length === 0) {
    const row = element("div", "character");
    row.append(element("p", "empty", "No characters"));
    row.append(playButton("Create Character", set, account, null, reason));
    card.append(row);
  }

  return card;
}

// The account's name, which collapses its card
function collapseButton(set, account, card) {
  const key = accountKey(set, account);

  const name = button("", "account-name", () => {
    setCollapsed(key, !collapsed.has(key));
    showCollapsed();
  });

  const showCollapsed = () => {
    card.classList.toggle("collapsed", collapsed.has(key));
    name.setAttribute("aria-expanded", String(!collapsed.has(key)));
  };

  name.append(element("span", "chevron"));
  name.append(element("span", "", account.name));
  showCollapsed();
  return name;
}

function setCollapsed(key, isCollapsed) {
  if (isCollapsed) {
    collapsed.add(key);
  } else {
    collapsed.delete(key);
  }

  localStorage.setItem(COLLAPSED, JSON.stringify(Array.from(collapsed)));
}

function characterRow(set, account, character, reason) {
  const row = element("div", "character");
  const about = element("div", "");
  const where = [character.ship, character.station].filter((text) => text !== null);

  about.append(element("b", "", character.name));

  if (account.inGame === character.id) {
    about.append(element("span", "badge good", "In Game"));
  }

  about.append(element("p", "note", where.join(" · ")));

  row.append(about);
  row.append(playButton("Play", set, account, character.id, reason));
  return row;
}

function playButton(text, set, account, character, reason) {
  const play = button(text, "primary", () => {
    startCharacter(set, account, character);
  });

  play.title = accountReason(set, account) || reason;
  play.disabled = play.title !== "";

  const isLastStarted = lastStarted.get(accountKey(set, account)) === character;
  play.classList.toggle("loading", isLastStarted && isStarting(set, account));
  return play;
}

function accountKey(set, account) {
  return JSON.stringify([set.id, account.name]);
}

async function startCharacter(set, account, character) {
  const key = accountKey(set, account);

  pressed.add(key);
  lastStarted.set(key, character);

  await playGame("play_character", { set: set.id, account: account.name, character });
  await refresh();

  pressed.delete(key);
  show();
}

function isStarting(set, account) {
  if (account.loggedIn) {
    return false;
  }

  return account.starting || pressed.has(accountKey(set, account));
}

// Why the account can't be played, or "" if it can. An account can only be logged in once
function accountReason(set, account) {
  if (!account.signedIn) {
    return "Sign in to the account first";
  }

  if (isStarting(set, account)) {
    return "A client is starting for this account";
  }

  if (account.loggedIn) {
    return "This account is already logged in";
  }

  return "";
}

function element(tag, className, text = "") {
  const made = document.createElement(tag);
  made.className = className;
  made.textContent = text;
  return made;
}

function button(text, className, press) {
  const made = element("button", className, text);
  made.addEventListener("click", press);
  return made;
}

// Changes

function signIn(name) {
  hideError();
  openSignIn(shownSet(), name, refresh);
}

function signOut(set, account) {
  setCollapsed(accountKey(set, account), false);
  return change("sign_out", { set: set.id, account: account.name });
}

function confirmAddress() {
  const set = shownSet();
  return change("confirm_address", { set: set.id, address: set.newAddress });
}

async function change(command, values) {
  hideError();

  try {
    await invoke(command, values);
  } catch (error) {
    showError(error);
  }

  await refresh();
}

async function pressSwitch() {
  hideError();
  const error = await switchToServer(shownSet().id);

  if (error !== null) {
    showError(error);
  }

  await refresh();
}

function showError(error) {
  errorText.hidden = false;
  errorText.textContent = capitalized(error);
}

function hideError() {
  errorText.hidden = true;
}

// Refreshing

let lastServer = "";

// Called every second, but the sets are only loaded again when the server changed
function serverChanged() {
  show();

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

onChange(serverChanged);
watchCharacters();

// The tab always opens on the server in use
tabButton.addEventListener("click", () => {
  shownId = null;
  hideError();
  refresh();
});

select.addEventListener("change", () => {
  shownId = select.value;
  hideError();
  show();
});

switchButton.addEventListener("click", pressSwitch);
signInButton.addEventListener("click", () => signIn(""));
confirmButton.addEventListener("click", confirmAddress);
