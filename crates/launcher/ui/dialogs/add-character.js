// The popup that adds characters to a group. It stays open, so several can be added.

import { button, element } from "../tabs/characters/elements.js";
import { change, onSets, shownSet } from "../tabs/characters/sets.js";

const dialog = document.getElementById("add-dialog");
const title = document.getElementById("add-title");
const list = document.getElementById("add-list");

let groupId = null;

// What the list was last built from, like in accounts.js
let built = "";

export function openAddCharacter(id) {
  groupId = id;
  built = "";
  dialog.showModal();
  showCharacters(shownSet());
}

function showCharacters(set) {
  if (!dialog.open) {
    return;
  }

  const group = set.groups.find((group) => group.id === groupId);

  if (group === undefined) {
    dialog.close();
    return;
  }

  const data = JSON.stringify([set.accounts, group]);

  if (data === built) {
    return;
  }

  built = data;
  title.textContent = `Add to ${group.name}`;

  const accounts = set.accounts.filter((account) => account.characters.length > 0);
  list.replaceChildren(...accounts.map((account) => accountPart(set, group, account)));
}

// A group can only have one character from each account
function accountPart(set, group, account) {
  const part = element("div", "add-account");
  const member = group.members.find((member) => member.account === account.name);

  part.append(element("p", "", account.name));

  for (const character of account.characters) {
    const row = button(character.name, "add-character", () => {
      change("add_to_group", {
        set: set.id,
        group: group.id,
        account: account.name,
        character: character.id,
      });
    });

    row.disabled = member !== undefined;

    if (member !== undefined && member.character === character.id) {
      row.append(element("span", "badge good", "Added"));
    }

    part.append(row);
  }

  return part;
}

onSets(showCharacters);
