// Dragging characters in the Groups list: to another place in their group, or to another group.
// Holding Ctrl copies the character to the other group.

import { change, showSets } from "./sets.js";

// The dragged character's account and group, or null
let dragged = null;

// The list isn't built again while something is dragged, since that would interrupt it
export function isDragging() {
  return dragged !== null;
}

export function makeDraggable(row, group, account) {
  row.draggable = true;
  row.dataset.account = account.name;

  row.addEventListener("dragstart", (event) => {
    dragged = { group, account: account.name };
    event.dataTransfer.setData("application/x-character", "");
    event.dataTransfer.effectAllowed = "copyMove";
    row.classList.add("dragged");
  });

  row.addEventListener("dragend", () => {
    dragged = null;
    row.classList.remove("dragged");
    showSets();
  });
}

export function acceptDrops(card, set, group) {
  card.addEventListener("dragover", (event) => {
    if (dragged === null) {
      return;
    }

    // Without this, the browser doesn't allow a drop
    event.preventDefault();
    event.dataTransfer.dropEffect = isCopy(event, group) ? "copy" : "move";
    showTarget(card, group, rowBelow(card, event.clientY));
  });

  card.addEventListener("dragleave", (event) => {
    if (!card.contains(event.relatedTarget)) {
      hideTarget(card);
    }
  });

  card.addEventListener("drop", (event) => {
    if (dragged === null) {
      return;
    }

    event.preventDefault();
    hideTarget(card);

    const next = rowBelow(card, event.clientY);

    const move = {
      account: dragged.account,
      from: dragged.group.id,
      to: group.id,
      before: next === null ? null : next.dataset.account,
      copy: isCopy(event, group),
    };

    change("move_member", { set: set.id, change: move });
  });
}

// A group can't have the same character twice, so Ctrl does nothing in the character's own group
function isCopy(event, group) {
  return event.ctrlKey && group.id !== dragged.group.id;
}

function rowsOf(card) {
  return Array.from(card.querySelectorAll("[draggable]"));
}

// The row the character would be dropped in front of, or null for the end of the group
function rowBelow(card, y) {
  for (const row of rowsOf(card)) {
    const box = row.getBoundingClientRect();

    if (y < box.top + box.height / 2) {
      return row;
    }
  }

  return null;
}

// Shows a line where the character would go, or the group in red if it can't be dropped there
function showTarget(card, group, next) {
  hideTarget(card);

  const isOther = group.id !== dragged.group.id;

  if (isOther && group.members.some((member) => member.account === dragged.account)) {
    card.classList.add("drop-refused");
    return;
  }

  card.classList.add("drop-target");

  if (next !== null) {
    next.classList.add("drop-before");
    return;
  }

  const last = rowsOf(card).pop();

  if (last !== undefined) {
    last.classList.add("drop-after");
  }
}

function hideTarget(card) {
  card.classList.remove("drop-target", "drop-refused");

  for (const row of rowsOf(card)) {
    row.classList.remove("drop-before", "drop-after");
  }
}
