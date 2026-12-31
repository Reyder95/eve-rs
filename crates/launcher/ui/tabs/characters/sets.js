// The server sets, which one is shown, and changing them.

import { capitalized, invoke } from "../../bridge.js";

const errorText = document.getElementById("set-error");

// The server sets from view.rs, or null until the first answer
let sets = null;

// The set being shown, or null for the one in use
let shownId = null;

// Counts the refreshes, so an answer that arrives after a newer one started is discarded
let lastRefresh = 0;
let newestRefresh = null;

const listeners = [];

// `show` is called with the shown set every time something may have changed
export function onSets(show) {
  listeners.push(show);
}

export function showSets() {
  const set = shownSet();

  if (set === null) {
    return;
  }

  for (const show of listeners) {
    show(set);
  }
}

export function allSets() {
  return sets;
}

export function shownSet() {
  if (sets === null) {
    return null;
  }

  const inUse = sets.find((set) => set.inUse);
  return sets.find((set) => set.id === shownId) || inUse;
}

// null shows the set in use
export function chooseSet(id) {
  shownId = id;
  hideError();
  showSets();
}

// Finishes once the newest server sets are shown
export function refresh() {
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

  showSets();
}

// Runs a command that changes the sets
export async function change(command, values) {
  hideError();

  try {
    await invoke(command, values);
  } catch (error) {
    showError(error);
  }

  await refresh();
}

export function showError(error) {
  errorText.hidden = false;
  errorText.textContent = capitalized(error);
}

export function hideError() {
  errorText.hidden = true;
}
