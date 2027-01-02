// The popup that creates, renames or deletes a group.

import { capitalized, invoke } from "../bridge.js";
import { setCollapsed } from "../tabs/characters/collapse.js";
import { groupKey } from "../tabs/characters/groups.js";
import { refresh } from "../tabs/characters/sets.js";

const dialog = document.getElementById("group-dialog");
const form = document.getElementById("group-form");
const title = document.getElementById("group-title");
const nameField = document.getElementById("group-name");
const errorText = document.getElementById("group-error");
const deleteButton = document.getElementById("group-delete");
const cancelButton = document.getElementById("group-cancel");
const confirmButton = document.getElementById("group-confirm");

let set = null;

// The group being edited, or null for a new one
let group = null;

export function openGroup(serverSet, editedGroup) {
  set = serverSet;
  group = editedGroup;

  const isNew = group === null;
  title.textContent = isNew ? "New Group" : "Edit Group";
  confirmButton.textContent = isNew ? "Create" : "Save";
  deleteButton.hidden = isNew;
  nameField.value = isNew ? "" : group.name;
  errorText.textContent = "";

  dialog.showModal();
  nameField.focus();
}

function save(event) {
  // The popup stays open if the name can't be used
  event.preventDefault();
  const name = nameField.value;

  if (group === null) {
    run("create_group", { set: set.id, name });
  } else {
    run("rename_group", { set: set.id, group: group.id, name });
  }
}

function deleteGroup() {
  setCollapsed(groupKey(set, group), false);
  run("delete_group", { set: set.id, group: group.id });
}

async function run(command, values) {
  try {
    await invoke(command, values);
  } catch (error) {
    errorText.textContent = capitalized(error);
    return;
  }

  dialog.close();
  refresh();
}

form.addEventListener("submit", save);
deleteButton.addEventListener("click", deleteGroup);
cancelButton.addEventListener("click", () => dialog.close());
