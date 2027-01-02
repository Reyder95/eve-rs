// The Groups list: characters from different accounts that are started together.

import { openAddCharacter } from "../../dialogs/add-character.js";
import { openGroup } from "../../dialogs/group.js";
import { collapseButton } from "./collapse.js";
import { acceptDrops, isDragging, makeDraggable } from "./drag.js";
import { button, element } from "./elements.js";
import { accountReason, isStarting, pressedKeys, setReason, startCharacter } from "./play.js";
import { change, hideError, onSets, shownSet } from "./sets.js";

const list = document.getElementById("groups");
const newButton = document.getElementById("new-group");

// What the list was last built from, like in accounts.js
let built = "";

function showGroups(set) {
  newButton.disabled = !set.accounts.some((account) => account.characters.length > 0);

  const reason = setReason(set);
  const data = JSON.stringify([set, reason, pressedKeys()]);

  if (data === built || isDragging()) {
    return;
  }

  built = data;

  if (set.groups.length === 0) {
    list.replaceChildren(element("p", "empty", "No groups"));
    return;
  }

  list.replaceChildren(...set.groups.map((group) => groupCard(set, group, reason)));
}

export function groupKey(set, group) {
  return JSON.stringify([set.id, "group", group.id]);
}

// The account and character of each member
function membersOf(set, group) {
  const members = [];

  for (const member of group.members) {
    const account = set.accounts.find((account) => account.name === member.account);

    if (account !== undefined) {
      const character = account.characters.find((character) => character.id === member.character);
      members.push({ account, character });
    }
  }

  return members;
}

function groupCard(set, group, reason) {
  const members = membersOf(set, group);
  const card = element("div", "card set-card");
  const head = element("div", "card-head");
  const name = element("h3", "");

  name.append(collapseButton(card, groupKey(set, group), group.name));
  head.append(name);

  const inGame = members.filter(isInGame).length;

  if (inGame > 0) {
    const text = `${inGame} of ${members.length} In Game`;
    head.append(element("span", "badge good when-collapsed", text));
  }

  head.append(button("Edit", "secondary", () => edit(set, group)));
  head.append(button("Add", "secondary", () => add(group)));
  head.append(playButton(set, members, reason));
  card.append(head);

  for (const { account, character } of members) {
    card.append(memberRow(set, group, account, character));
  }

  if (members.length === 0) {
    const row = element("div", "character");
    row.append(element("p", "empty", "No characters"));
    card.append(row);
  }

  acceptDrops(card, set, group);
  return card;
}

function isInGame({ account, character }) {
  return account.inGame === character.id;
}

function memberRow(set, group, account, character) {
  const row = element("div", "character");
  const about = element("div", "");

  about.append(element("b", "", character.name));
  about.append(...memberBadges(set, account, character));
  about.append(element("p", "note", account.name));

  const remove = button("Remove", "secondary", () => {
    change("remove_from_group", { set: set.id, group: group.id, account: account.name });
  });

  row.append(about);
  row.append(remove);
  makeDraggable(row, group, account);
  return row;
}

function memberBadges(set, account, character) {
  if (!account.signedIn) {
    return [element("span", "badge bad", "Signed Out")];
  }

  if (isStarting(set, account)) {
    return [element("span", "badge", "Starting")];
  }

  if (isInGame({ account, character })) {
    return [element("span", "badge good", "In Game")];
  }

  if (!account.loggedIn) {
    return [];
  }

  // The account can be logged in with another character than the group's
  const other = account.characters.find((character) => character.id === account.inGame);
  const text = other === undefined ? "Selecting Character" : `Playing ${other.name}`;
  return [element("span", "badge", text)];
}

// Starts every member that can be started, all at the same time
function playButton(set, members, reason) {
  const ready = members.filter(({ account }) => accountReason(set, account) === "");

  const play = button("Play", "primary", () => {
    for (const { account, character } of ready) {
      startCharacter(set, account, character);
    }
  });

  play.title = reason;
  play.disabled = reason !== "" || ready.length === 0;

  // Members that weren't started yet can still be played while the others start
  const starting = members.some(({ account }) => isStarting(set, account));
  play.classList.toggle("loading", starting && play.disabled);
  return play;
}

function edit(set, group) {
  hideError();
  openGroup(set, group);
}

function add(group) {
  hideError();
  openAddCharacter(group.id);
}

onSets(showGroups);

newButton.addEventListener("click", () => {
  hideError();
  openGroup(shownSet(), null);
});
