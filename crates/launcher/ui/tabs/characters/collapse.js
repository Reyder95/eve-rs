// Collapsing the cards of accounts and groups. They stay collapsed when the launcher opens again.

import { button, element } from "./elements.js";

const SAVED = "collapsedAccounts";

// The keys of the collapsed cards
const collapsed = new Set(JSON.parse(localStorage.getItem(SAVED) || "[]"));

// The card's title, which collapses it
export function collapseButton(card, key, text) {
  const title = button("", "card-title", () => {
    setCollapsed(key, !collapsed.has(key));
    show();
  });

  const show = () => {
    card.classList.toggle("collapsed", collapsed.has(key));
    title.setAttribute("aria-expanded", String(!collapsed.has(key)));
  };

  title.append(element("span", "chevron"));
  title.append(element("span", "", text));
  show();
  return title;
}

export function setCollapsed(key, isCollapsed) {
  if (isCollapsed) {
    collapsed.add(key);
  } else {
    collapsed.delete(key);
  }

  localStorage.setItem(SAVED, JSON.stringify(Array.from(collapsed)));
}
