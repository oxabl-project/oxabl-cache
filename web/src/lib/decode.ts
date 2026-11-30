import { ARRAY_ITEMS_MAX, STRING_CHARS_MAX } from "./limits.ts";
import { err, ok, type Result } from "./result.ts";

/** Names the place in a JSON value that did not have the expected shape. */
export interface DecodeError {
  readonly path: string;
  readonly expected: string;
}

/** Turns an untyped JSON value into a typed one, or says where it differs. */
export type Decoder<T> = (value: unknown, path: string) => Result<T, DecodeError>;

function mismatch(path: string, expected: string): Result<never, DecodeError> {
  return err({ path, expected });
}

export function describeDecodeError(error: DecodeError): string {
  return `${error.path}: expected ${error.expected}`;
}

export const string: Decoder<string> = (value, path) => {
  if (typeof value !== "string") {
    return mismatch(path, "a string");
  }
  if (value.length > STRING_CHARS_MAX) {
    return mismatch(path, `a string of at most ${String(STRING_CHARS_MAX)} characters`);
  }
  return ok(value);
};

export const boolean: Decoder<boolean> = (value, path) =>
  typeof value === "boolean" ? ok(value) : mismatch(path, "a boolean");

export const wholeNumber: Decoder<number> = (value, path) =>
  typeof value === "number" && Number.isSafeInteger(value) && value >= 0
    ? ok(value)
    : mismatch(path, "a whole number that is not negative");

export function matching(pattern: RegExp, description: string): Decoder<string> {
  return (value, path) => {
    const text = string(value, path);
    if (!text.ok) {
      return text;
    }
    return pattern.test(text.value) ? text : mismatch(path, description);
  };
}

export function nullable<T>(inner: Decoder<T>): Decoder<T | null> {
  return (value, path) => (value === null ? ok(null) : inner(value, path));
}

export function arrayOf<T>(inner: Decoder<T>): Decoder<readonly T[]> {
  return (value, path) => {
    if (!Array.isArray(value)) {
      return mismatch(path, "an array");
    }
    if (value.length > ARRAY_ITEMS_MAX) {
      return mismatch(path, `an array of at most ${String(ARRAY_ITEMS_MAX)} items`);
    }
    const items: T[] = [];
    for (const [index, element] of value.entries()) {
      const item = inner(element, `${path}[${String(index)}]`);
      if (!item.ok) {
        return item;
      }
      items.push(item.value);
    }
    return ok(items);
  };
}

/** Narrows to a JSON object: not null, not an array. */
export function asObject(value: unknown, path: string): Result<object, DecodeError> {
  if (typeof value === "object" && value !== null && !Array.isArray(value)) {
    return ok(value);
  }
  return mismatch(path, "an object");
}

/** Reads one own property of a decoded object and decodes it. */
export function field<T>(
  source: object,
  key: string,
  inner: Decoder<T>,
  path: string,
): Result<T, DecodeError> {
  const raw: unknown = Object.hasOwn(source, key) ? Reflect.get(source, key) : undefined;
  return inner(raw, `${path}.${key}`);
}

/** Parses JSON text; the only place `JSON.parse` is called. */
export function parseJson(text: string): Result<unknown, DecodeError> {
  try {
    const parsed: unknown = JSON.parse(text);
    return ok(parsed);
  } catch {
    return mismatch("$", "JSON text");
  }
}

/** Decodes an object that holds one array under `key`, such as `{"users": [...]}`. */
export function listIn<T>(key: string, item: Decoder<T>): Decoder<readonly T[]> {
  return (value, path) => {
    const source = asObject(value, path);
    if (!source.ok) {
      return source;
    }
    return field(source.value, key, arrayOf(item), path);
  };
}

/** An object member that may be absent or `null`; either reads as `null`. */
export function optional<T>(inner: Decoder<T>): Decoder<T | null> {
  return (value, path) => (value === undefined || value === null ? ok(null) : inner(value, path));
}

export const bytes: Decoder<Uint8Array> = (value, path) =>
  value instanceof Uint8Array ? ok(value) : mismatch(path, "bytes");

/** A string that is one of `allowed`; the decoder returns the matching member. */
export function oneOf<const T extends string>(allowed: readonly T[]): Decoder<T> {
  return (value, path) => {
    const found = allowed.find((candidate) => candidate === value);
    return found === undefined ? mismatch(path, `one of ${allowed.join(", ")}`) : ok(found);
  };
}
