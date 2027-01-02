// The Accounts list: each account with its characters, signing in, and playing one.

import { openSignIn } from "../../dialogs/sign-in.js";
import { collapseButton, setCollapsed } from "./collapse.js";
import { button, element } from "./elements.js";
import {
  accountKey,
  accountReason,
  isCharacterStarting,
  isStarting,
  pressedKeys,
  setReason,
  startCharacter,
} from "./play.js";
import { change, hideError, onSets, refresh, shownSet } from "./sets.js";

const list = document.getElementById("accounts");
const addButton = document.getElementById("set-sign-in");

// What the list was last built from. It's only built again when it changes, since that would
// interrupt a click
let built = "";

function showAccounts(set) {
  addButton.disabled = !canSignIn(set);

  const reason = setReason(set);
  const data = JSON.stringify([set, reason, pressedKeys()]);

  if (data === built) {
    return;
  }

  built = data;

  if (set.accounts.length === 0) {
    const text = set.online ? "Add an account to see its characters" : "No characters";
    list.replaceChildren(element("p", "empty", text));
    return;
  }

  list.replaceChildren(...set.accounts.map((account) => accountCard(set, account, reason)));
}

function canSignIn(set) {
  return set.inUse && set.online && set.newAddress === null;
}

function accountCard(set, account, reason) {
  const card = element("div", "card set-card");
  const head = element("div", "card-head");
  const name = element("h3", "");

  name.append(collapseButton(card, accountKey(set, account), account.name));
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
    again.disabled = !canSignIn(set);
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
  row.append(playButton("Play", set, account, character, reason));
  return row;
}

function playButton(text, set, account, character, reason) {
  const play = button(text, "primary", () => {
    startCharacter(set, account, character);
  });

  play.title = accountReason(set, account) || reason;
  play.disabled = play.title !== "";
  play.classList.toggle("loading", isCharacterStarting(set, account, character));
  return play;
}

function signIn(name) {
  hideError();
  openSignIn(shownSet(), name, refresh);
}

function signOut(set, account) {
  setCollapsed(accountKey(set, account), false);
  change("sign_out", { set: set.id, account: account.name });
}

onSets(showAccounts);
addButton.addEventListener("click", () => signIn(""));
