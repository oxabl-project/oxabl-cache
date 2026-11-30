import { el } from "../lib/dom.ts";

async function copy(value: string, status: HTMLElement): Promise<void> {
  try {
    await navigator.clipboard.writeText(value);
    status.textContent = "Copied.";
  } catch {
    status.textContent = "The browser refused to copy. Select the text and copy it.";
  }
}

/** A button that puts `value` on the clipboard and says so in a live region. */
export function copyButton(label: string, value: string): HTMLElement {
  const status = el("span", { className: "copy-status", attributes: { role: "status" } });
  const button = el("button", { className: "button", attributes: { type: "button" } }, label);
  button.addEventListener("click", () => {
    void copy(value, status);
  });
  return el("p", { className: "actions" }, button, status);
}
