// The Server tab: the status badge, the log, and the tab's icon, which shows the state on every tab.

import { externalStatusText, listen, onChange, shared, showTab } from "../bridge.js";

const serverTab = document.getElementById("server-tab");
const serverBadge = document.getElementById("server-online");
const serverMessage = document.getElementById("server-message");
const serverLog = document.getElementById("server-log");
const serverUsage = document.getElementById("server-usage");
const serverMemory = document.getElementById("server-memory");
const serverPeakMemory = document.getElementById("server-peak-memory");
const serverCpu = document.getElementById("server-cpu");
const serverPeakCpu = document.getElementById("server-peak-cpu");

const MAX_LOG_LINES = 1000;

// How each state from server.rs is shown
const SERVER_STATES = {
  off: { text: "Offline", badge: "bad", message: "" },
  starting: { text: "Starting", badge: "", message: "The first start takes longer..." },
  running: { text: "Online", badge: "good", message: "" },
  failed: {
    text: "Offline",
    badge: "bad",
    message: "The server stopped unexpectedly. Check the log for the error",
  },
};

let lastState = null;

function showServer() {
  if (shared.serverError !== null) {
    showBadge("Error", "bad");
    serverMessage.textContent = shared.serverError;
    showUsage(null);
    return;
  }

  if (shared.server === null) {
    return;
  }

  const { state } = shared.server;
  const shown = SERVER_STATES[state];

  showBadge(shown.text, shown.badge);
  serverMessage.textContent = messageFor(state);
  showUsage(shared.server.usage);

  for (const name of Object.keys(SERVER_STATES)) {
    serverTab.classList.toggle(name, name === state);
  }

  // Opens the log once, when the server fails
  if (state === "failed" && lastState !== "failed") {
    showTab("server");
  }

  lastState = state;
}

function showBadge(text, color) {
  serverBadge.className = `badge ${color}`;
  serverBadge.textContent = text;
}

// `usage` is null unless the server was started here
function showUsage(usage) {
  serverUsage.hidden = usage === null;

  if (usage === null) {
    return;
  }

  serverMemory.textContent = memoryText(usage.memory);
  serverPeakMemory.textContent = memoryText(usage.peakMemory);
  serverCpu.textContent = `${usage.cpu.toFixed(1)}%`;
  serverPeakCpu.textContent = `${usage.peakCpu.toFixed(1)}%`;
}

function memoryText(bytes) {
  const megabytes = bytes / 1024 / 1024;

  if (megabytes < 1024) {
    return `${Math.round(megabytes)} MB`;
  }

  return `${(megabytes / 1024).toFixed(2)} GB`;
}

function messageFor(state) {
  if (shared.external.enabled) {
    return `${externalStatusText()}. The log isn't available for an external server`;
  }

  const active = state === "starting" || state === "running";

  if (active && !shared.server.startedHere) {
    return "The server was started outside the launcher, so its log isn't available";
  }

  return SERVER_STATES[state].message;
}

export function addLogLine(text) {
  // Only follows the newest line if the log was already scrolled to the end
  const distanceFromEnd = serverLog.scrollHeight - serverLog.scrollTop - serverLog.clientHeight;
  const follow = distanceFromEnd < 40;

  const line = document.createElement("div");
  line.textContent = text;
  serverLog.append(line);

  if (serverLog.childElementCount > MAX_LOG_LINES) {
    serverLog.firstElementChild.remove();
  }

  if (follow) {
    serverLog.scrollTop = serverLog.scrollHeight;
  }
}

export function clearLog() {
  serverLog.replaceChildren();
}

onChange(showServer);

listen("server-log", (event) => addLogLine(event.payload));
