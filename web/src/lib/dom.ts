import { assert } from "./assert.ts";

export type Child = Node | string;

export interface Props {
  readonly className?: string;
  readonly attributes?: Readonly<Record<string, string>>;
}

/** Builds an element. Text becomes text nodes, never markup, so Trusted Types holds. */
export function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: Props,
  ...children: readonly Child[]
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  if (props.className !== undefined) {
    element.className = props.className;
  }
  for (const [name, value] of Object.entries(props.attributes ?? {})) {
    element.setAttribute(name, value);
  }
  element.append(...children);
  return element;
}

export function text(tag: "p" | "span" | "code" | "strong", content: string): HTMLElement {
  return el(tag, {}, content);
}

/** Finds an element the page's markup promises. A missing one is a programmer error. */
export function requireElement(id: string): HTMLElement {
  const found = document.getElementById(id);
  assert(found !== null, `the page has an element with id ${id}`);
  return found;
}

export function requireInput(id: string): HTMLInputElement {
  const found = requireElement(id);
  assert(found instanceof HTMLInputElement, `${id} is an input`);
  return found;
}

export function requireButton(id: string): HTMLButtonElement {
  const found = requireElement(id);
  assert(found instanceof HTMLButtonElement, `${id} is a button`);
  return found;
}

export interface Column<T> {
  readonly heading: string;
  readonly cell: (row: T) => Child;
}

/** A table inside a focusable scroll area, so a wide table stays usable by keyboard. */
export function table<T>(
  caption: string,
  columns: readonly Column<T>[],
  rows: readonly T[],
): HTMLElement {
  const head = el(
    "tr",
    {},
    ...columns.map((column) => el("th", { attributes: { scope: "col" } }, column.heading)),
  );
  const body = el(
    "tbody",
    {},
    ...rows.map((row) => el("tr", {}, ...columns.map((column) => el("td", {}, column.cell(row))))),
  );
  const grid = el(
    "table",
    {},
    el("caption", { className: "visually-hidden" }, caption),
    el("thead", {}, head),
    body,
  );
  return el(
    "div",
    {
      className: "scroll",
      attributes: { tabindex: "0", role: "region", "aria-label": `${caption} (scrollable)` },
    },
    grid,
  );
}

/** A definition list of label and value pairs. */
export function facts(pairs: readonly (readonly [string, Child])[]): HTMLElement {
  const list = el("dl", { className: "facts" });
  for (const [label, value] of pairs) {
    list.append(el("dt", {}, label), el("dd", {}, value));
  }
  return list;
}
