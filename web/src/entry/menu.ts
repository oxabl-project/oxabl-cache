import { assert } from "../lib/assert.ts";
import { requireElement } from "../lib/dom.ts";

/** Tailwind's `sm` breakpoint, written once here and once as `sm:hidden` in the markup. */
const DESKTOP_QUERY = "(min-width: 40rem)";

interface Menu {
  readonly control: HTMLElement;
  readonly panel: HTMLDialogElement;
  lockedScrollY: number;
  /** A fragment link hands the final scroll position to the browser. */
  restoreScroll: boolean;
  returnFocus: boolean;
}

function lockScroll(menu: Menu, offset: number): void {
  menu.lockedScrollY = offset;
  const { style } = document.body;
  style.position = "fixed";
  style.top = `-${String(offset)}px`;
  // A fixed body with no width shrinks to its content and the page reflows behind the backdrop.
  style.width = "100%";
}

function releaseScroll(menu: Menu, restore: boolean): void {
  const { style } = document.body;
  style.position = "";
  style.top = "";
  style.width = "";
  if (!restore) {
    return;
  }
  // The page smooth-scrolls; putting the reader back must not animate.
  const root = document.documentElement;
  const previous = root.style.scrollBehavior;
  root.style.scrollBehavior = "auto";
  window.scrollTo(0, menu.lockedScrollY);
  root.style.scrollBehavior = previous;
}

function open(menu: Menu): void {
  if (menu.panel.open) {
    return;
  }
  // The lock follows `showModal()`: every release hangs off the close event, and a lock taken
  // first would have nothing to undo it if `showModal()` threw.
  const offset = window.scrollY;
  menu.panel.showModal();
  lockScroll(menu, offset);
  menu.control.setAttribute("aria-expanded", "true");
}

function close(menu: Menu): void {
  if (menu.panel.open) {
    menu.panel.close();
  }
}

function onClose(menu: Menu): void {
  menu.control.setAttribute("aria-expanded", "false");
  releaseScroll(menu, menu.restoreScroll);
  // A hidden control cannot take focus: that is the width backstop, and focus falls to the body.
  if (menu.returnFocus && menu.control.offsetParent !== null) {
    menu.control.focus({ preventScroll: true });
  }
  menu.restoreScroll = true;
  menu.returnFocus = true;
}

function onPanelClick(menu: Menu, event: MouseEvent): void {
  const { target } = event;
  // The dialog's box is exactly its content box, so a click on the dialog itself is the backdrop.
  if (target === menu.panel) {
    close(menu);
    return;
  }
  if (!(target instanceof Element)) {
    return;
  }
  if (target.closest("[data-menu-close]") !== null) {
    close(menu);
    return;
  }
  if (target.closest("[data-menu-sign-out]") !== null) {
    requireElement("sign-out").click();
    return;
  }
  const link = target.closest("a");
  if (link === null) {
    return;
  }
  if (link.getAttribute("href")?.startsWith("#") === true) {
    menu.restoreScroll = false;
    menu.returnFocus = false;
    releaseScroll(menu, false);
  }
  close(menu);
}

/** Opens the bottom panel below 640px. It closes at once when the viewport grows past it. */
export function startMenu(): void {
  const panel = requireElement("menu-panel");
  assert(panel instanceof HTMLDialogElement, "the menu panel is a dialog");
  const menu: Menu = {
    control: requireElement("menu-control"),
    panel,
    lockedScrollY: 0,
    restoreScroll: true,
    returnFocus: true,
  };
  panel.addEventListener("close", () => {
    onClose(menu);
  });
  menu.control.addEventListener("click", () => {
    open(menu);
  });
  panel.addEventListener("click", (event) => {
    onPanelClick(menu, event);
  });
  const desktop = window.matchMedia(DESKTOP_QUERY);
  const closeIfDesktop = (): void => {
    if (desktop.matches) {
      close(menu);
    }
  };
  desktop.addEventListener("change", closeIfDesktop);
  closeIfDesktop();
  // A back-forward cache restore resumes frozen script instead of running this again.
  window.addEventListener("pageshow", (event) => {
    if (event.persisted) {
      closeIfDesktop();
    }
  });
}
