import { STRING_CHARS_MAX } from './limits';

/** Parses JSON text, or `undefined` when it is not JSON. */
export function parseJson(text: string): unknown {
    try {
        return JSON.parse(text) as unknown;
    } catch {
        return undefined;
    }
}

/** The members of a JSON object, or `null` for anything else. */
export function objectOf(value: unknown): Readonly<Record<string, unknown>> | null {
    return typeof value === 'object' && value !== null && !Array.isArray(value)
        ? (value as Record<string, unknown>)
        : null;
}

/** A string member of a JSON object, or `null` when it is missing, not a string or too long. */
export function stringField(object: Readonly<Record<string, unknown>> | null, name: string): string | null {
    const value = object?.[name];
    return typeof value === 'string' && value.length <= STRING_CHARS_MAX ? value : null;
}

/** A list of strings, or `null` when it is something else. */
export function stringsField(object: Readonly<Record<string, unknown>> | null, name: string): string[] | null {
    const value = object?.[name];
    if (!Array.isArray(value) || !value.every((item) => typeof item === 'string' && item.length <= STRING_CHARS_MAX)) {
        return null;
    }
    return value as string[];
}
