// The popup that signs in to an account. The server creates it if it doesn't exist, unless new
// accounts are off.

import { capitalized, invoke } from "../bridge.js";

const dialog = document.getElementById("sign-in-dialog");
const form = document.getElementById("sign-in-form");
const title = document.getElementById("sign-in-title");
const account = document.getElementById("sign-in-account");
const passwordField = document.getElementById("sign-in-password-field");
const password = document.getElementById("sign-in-password");
const errorText = document.getElementById("sign-in-error");
const cancelButton = document.getElementById("sign-in-cancel");
const confirmButton = document.getElementById("sign-in-confirm");

// The server set to sign in to, from view.rs
let set = null;

let onSignedIn = null;
let busy = false;

// `name` is the account to sign in to again, or "" to add one. `signedIn` is called once it worked
export function openSignIn(serverSet, name, signedIn) {
  set = serverSet;
  onSignedIn = signedIn;

  title.textContent = name === "" ? "Add Account" : "Sign In";
  confirmButton.textContent = name === "" ? "Add" : "Sign In";

  account.value = name;
  password.value = "";
  errorText.textContent = "";

  // A new account always gets a password, in case the server checks them later
  const needsPassword = set.checkPasswords || set.autoCreateAccounts;
  passwordField.hidden = !needsPassword;
  password.required = needsPassword;

  setBusy(false);
  dialog.showModal();

  if (name !== "" && needsPassword) {
    password.focus();
  } else {
    account.focus();
  }
}

function setBusy(isBusy) {
  busy = isBusy;
  confirmButton.disabled = busy;
  cancelButton.disabled = busy;
}

async function signIn(event) {
  // The popup stays open until the server has answered
  event.preventDefault();

  if (busy) {
    return;
  }

  setBusy(true);
  errorText.textContent = "";

  try {
    await invoke("sign_in", {
      set: set.id,
      account: account.value,
      password: password.value,
    });

    dialog.close();
    onSignedIn();
  } catch (error) {
    errorText.textContent = capitalized(error);
  }

  setBusy(false);
}

form.addEventListener("submit", signIn);
cancelButton.addEventListener("click", () => dialog.close());

dialog.addEventListener("close", () => {
  password.value = "";
});

// Escape closes a dialog, which would hide the server's answer
dialog.addEventListener("keydown", (event) => {
  if (busy && event.key === "Escape") {
    event.preventDefault();
  }
});
