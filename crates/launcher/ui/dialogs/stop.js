// The popup that asks before enabling an external server stops the one that's running.

import { stepTime } from "../bridge.js";

const dialog = document.getElementById("stop-dialog");
const question = document.getElementById("stop-question");
const progress = document.getElementById("stop-progress");
const confirmButton = document.getElementById("stop-confirm");

// Answers the question that's being asked. Only the first answer counts
let answer = null;

// Finishes once "Stopping Server..." has been shown long enough to read
let progressShown = Promise.resolve();

// Gives true for Stop Server, and leaves the popup open until finishStopping
export function askToStopServer() {
  question.hidden = false;
  progress.hidden = true;
  dialog.showModal();

  return new Promise((resolve) => {
    answer = resolve;
  });
}

export async function finishStopping() {
  await progressShown;
  dialog.close();
}

confirmButton.addEventListener("click", () => {
  question.hidden = true;
  progress.hidden = false;
  progressShown = stepTime();
  answer(true);
});

dialog.addEventListener("close", () => answer(false));

// Escape closes a dialog, which would hide that the server is stopping
dialog.addEventListener("keydown", (event) => {
  if (!progress.hidden && event.key === "Escape") {
    event.preventDefault();
  }
});
