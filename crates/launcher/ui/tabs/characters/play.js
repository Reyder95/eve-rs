// Starting the game as a character, and which accounts can be started.

import { shared } from "../../bridge.js";
import { playGame } from "../home.js";
import { refresh, showSets } from "./sets.js";

// The keys of the accounts Play was pressed for, until their client's window opens. From then on
// the server sets say whether they're starting
const pressed = new Set();

// The ID of the character last started for each account, which shows the loading circle. It's null
// for creating one
const lastStarted = new Map();

export function accountKey(set, account) {
  return JSON.stringify([set.id, account.name]);
}

// Changes when Play is pressed and when it's done
export function pressedKeys() {
  return Array.from(pressed);
}

// `character` is null for creating one
export async function startCharacter(set, account, character) {
  const key = accountKey(set, account);
  const id = character === null ? null : character.id;
  const name = character === null ? account.name : character.name;

  pressed.add(key);
  lastStarted.set(key, id);

  await playGame("play_character", { set: set.id, account: account.name, character: id }, name);
  await refresh();

  pressed.delete(key);
  showSets();
}

export function isStarting(set, account) {
  if (account.loggedIn) {
    return false;
  }

  return account.starting || pressed.has(accountKey(set, account));
}

export function isCharacterStarting(set, account, character) {
  const id = character === null ? null : character.id;
  return isStarting(set, account) && lastStarted.get(accountKey(set, account)) === id;
}

// Why the set's characters can't be played, or "" if they can
export function setReason(set) {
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

// Why the account can't be played, or "" if it can. An account can only be logged in once
export function accountReason(set, account) {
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
