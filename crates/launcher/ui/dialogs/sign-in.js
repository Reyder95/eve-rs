// The popup that signs in to an account, or creates one if the server allows it.

import { capitalized, invoke } from "../bridge.js";

const dialog = document.getElementById("sign-in-dialog");
const form = document.getElementById("sign-in-form");
const title = document.getElementById("sign-in-title");
const serverText = document.getElementById("sign-in-server");
const account = document.getElementById("sign-in-account");
const passwordField = document.getElementById("sign-in-password-field");
const password = document.getElementById("sign-in-password");
const createField = document.getElementById("sign-in-create-field");
const create = document.getElementById("sign-in-create");
const warning = document.getElementById("sign-in-warning");
const errorText = document.getElementById("sign-in-error");
const cancelButton = document.getElementById("sign-in-cancel");
const confirmButton = document.getElementById("sign-in-confirm");

// The server set to sign in to, from view.rs
let set = null;

let onSignedIn = null;
let busy = false;

// What the button says, unless it creates an account
let confirmText = "";

// `name` is the account to sign in to again, or "" to add one. `signedIn` is called once it worked
export function openSignIn(serverSet, name, signedIn) {
  set = serverSet;
  onSignedIn = signedIn;

  title.textContent = name === "" ? "Add Account" : "Sign In";
  confirmText = name === "" ? "Add" : "Sign In";

  serverText.textContent = set.external ? `Server at ${set.name}` : "Local server";
  account.value = name;
  password.value = "";
  create.checked = false;
  createField.hidden = !set.autoCreateAccounts;
  warning.hidden = set.thisComputer;
  errorText.textContent = "";

  showFields();
  dialog.showModal();

  if (name !== "" && !passwordField.hidden) {
    password.focus();
  } else {
    account.focus();
  }
}

// A new account always gets a password, in case the server checks them later
function showFields() {
  const needsPassword = set.checkPasswords || create.checked;

  passwordField.hidden = !needsPassword;
  password.required = needsPassword;

  confirmButton.textContent = create.checked ? "Create Account" : confirmText;
  confirmButton.disabled = busy;
  cancelButton.disabled = busy;
}

async function signIn(event) {
  // The popup stays open until the server has answered
  event.preventDefault();

  if (busy) {
    return;
  }

  busy = true;
  errorText.textContent = "";
  showFields();

  try {
    await invoke("sign_in", {
      set: set.id,
      account: account.value,
      password: passwordField.hidden ? "" : password.value,
      create: create.checked,
    });

    dialog.close();
    onSignedIn();
  } catch (error) {
    errorText.textContent = capitalized(error);
  }

  busy = false;
  showFields();
}

form.addEventListener("submit", signIn);
create.addEventListener("change", showFields);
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
