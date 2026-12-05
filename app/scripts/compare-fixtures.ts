/// <reference types="node" />

// Usage: node --experimental-strip-types scripts/compare-fixtures.ts <committed> <fresh>
//
// Compares two directories of recordings of the cache server (tests/fixtures/server/) by shape:
// the calls, their statuses and headers, and for a JSON body the members and their types, at every
// depth. Ids, months, times, tokens and every other value are ignored, except the `code` and `reason` of an
// error: the app branches on them. Exits 1, naming each call and member that differs, when a fresh
// recording no longer matches the committed one that the app's tests replay.
import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';

/** The members whose values are part of the shape, in an error object (it has a `code` and a `message`). */
const KEPT_VALUES = new Set(['code', 'reason']);
/** An id as the server spells it: a letter, an underscore and 26 base32 characters. */
const ID = /\b[a-z]_[0-9a-hjkmnp-tv-z]{26}\b/gu;
/** The first bytes of a binary body: the format's magic and its version. */
const BINARY_PREFIX_BYTES = 6;

interface Shape {
    /** The types a value had; for a kept member, the string itself. */
    readonly kinds: Set<string>;
    /** How many objects were merged into this shape. */
    objects: number;
    readonly members: Map<string, Member>;
    /** The shape of every element of an array, merged; `undefined` when every array was empty. */
    element?: Shape;
}

interface Member {
    readonly shape: Shape;
    /** In how many of the merged objects the member was present. */
    seen: number;
}

type Json = null | boolean | number | string | readonly Json[] | { readonly [member: string]: Json };

function isObject(value: Json): value is { readonly [member: string]: Json } {
    return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function kindOf(value: Json): string {
    if (value === null) {
        return 'null';
    }
    if (Array.isArray(value)) {
        return 'array';
    }
    return typeof value;
}

function emptyShape(): Shape {
    return { kinds: new Set(), objects: 0, members: new Map() };
}

/** Adds what `value` looks like to `shape`. */
function absorb(shape: Shape, value: Json, keepValue: boolean): void {
    shape.kinds.add(keepValue && typeof value === 'string' ? `string ${JSON.stringify(value)}` : kindOf(value));
    if (Array.isArray(value)) {
        for (const item of value as readonly Json[]) {
            shape.element ??= emptyShape();
            absorb(shape.element, item, false);
        }
    } else if (isObject(value)) {
        shape.objects += 1;
        const inError = 'message' in value && 'code' in value;
        for (const [name, item] of Object.entries(value)) {
            let member = shape.members.get(name);
            if (member === undefined) {
                member = { shape: emptyShape(), seen: 0 };
                shape.members.set(name, member);
            }
            member.seen += 1;
            absorb(member.shape, item, inError && KEPT_VALUES.has(name));
        }
    }
}

function shapeOf(value: Json): Shape {
    const shape = emptyShape();
    absorb(shape, value, false);
    return shape;
}

function describe(shape: Shape): string {
    return [...shape.kinds].sort().join('|');
}

/** What differs between two shapes, each as a line that names the member by its path. */
function differences(expected: Shape, actual: Shape, where: string): string[] {
    if (describe(expected) !== describe(actual)) {
        return [`${where}: was ${describe(expected)}, now ${describe(actual)}`];
    }
    const found: string[] = [];
    const always = (member: Member, shape: Shape): string => (member.seen === shape.objects ? 'always' : 'sometimes');
    const names = new Set([...expected.members.keys(), ...actual.members.keys()]);
    for (const name of [...names].sort()) {
        const before = expected.members.get(name);
        const after = actual.members.get(name);
        const here = `${where}.${name}`;
        if (before === undefined && after !== undefined) {
            found.push(`${here}: added (${describe(after.shape)})`);
        } else if (before !== undefined && after === undefined) {
            found.push(`${here}: dropped (was ${describe(before.shape)})`);
        } else if (before !== undefined && after !== undefined) {
            if (always(before, expected) !== always(after, actual)) {
                found.push(`${here}: was ${always(before, expected)} there, now ${always(after, actual)}`);
            }
            found.push(...differences(before.shape, after.shape, here));
        }
    }
    if (expected.element !== undefined && actual.element !== undefined) {
        found.push(...differences(expected.element, actual.element, `${where}[]`));
    } else if (expected.element !== undefined || actual.element !== undefined) {
        const state = (shape: Shape): string => (shape.element === undefined ? 'empty' : 'not empty');
        found.push(`${where}: was ${state(expected)}, now ${state(actual)}`);
    }
    return found;
}

interface Recording {
    readonly method?: string;
    readonly path?: string;
    readonly status?: number;
    readonly headers?: { readonly [name: string]: string };
    readonly body?: Json;
    readonly body_base64?: string;
}

function load(directory: string, file: string): Json {
    return JSON.parse(readFileSync(path.join(directory, file), 'utf8')) as Json;
}

/** The month of a usage read, which is the month the recording ran. */
const MONTH = /\bmonth=\d{4}-\d{2}\b/gu;

function template(address: string): string {
    return address.replace(ID, '<id>').replace(MONTH, 'month=<month>');
}

function binaryPrefix(encoded: string): string {
    return Buffer.from(encoded, 'base64').subarray(0, BINARY_PREFIX_BYTES).toString('hex');
}

/** What the recording says about the call, apart from its JSON body. */
function callOf(recording: Recording): Record<string, string> {
    const headers = recording.headers ?? {};
    const call: Record<string, string> = {
        method: String(recording.method),
        route: template(String(recording.path)),
        status: String(recording.status),
        'header names': Object.keys(headers).sort().join(', '),
        'content-type': headers['content-type'] ?? '(none)',
        body: recording.body !== undefined ? 'json' : recording.body_base64 !== undefined ? 'binary' : 'none',
    };
    if ('etag' in headers) {
        call['etag form'] = (headers['etag'] ?? '').replace(/\d+/gu, '<n>');
    }
    if (recording.body_base64 !== undefined) {
        call['binary prefix'] = binaryPrefix(recording.body_base64);
    }
    return call;
}

/** Compares two recordings of one file: the call first, then the JSON body's shape. */
function compareRecording(expected: Recording, actual: Recording, name: string): string[] {
    const found: string[] = [];
    const was = callOf(expected);
    const now = callOf(actual);
    for (const field of Object.keys(was)) {
        if (was[field] !== now[field]) {
            found.push(`${name}: ${field} was ${String(was[field])}, now ${String(now[field] ?? '(none)')}`);
        }
    }
    if (expected.body !== undefined && actual.body !== undefined) {
        for (const line of differences(shapeOf(expected.body), shapeOf(actual.body), '$')) {
            found.push(`${name}: ${line}`);
        }
    }
    return found;
}

/** The problems between the committed recordings and a fresh recording; none when they agree in shape. */
function compareDirectories(committed: string, fresh: string): string[] {
    const list = (directory: string): string[] =>
        readdirSync(directory)
            .filter((file) => file.endsWith('.json'))
            .sort();
    const was = list(committed);
    const now = list(fresh);
    const problems: string[] = [];
    if (now.length === 0) {
        problems.push(`${fresh}: no recordings`);
    }
    for (const file of was.filter((file) => !now.includes(file))) {
        problems.push(`${file}: not recorded any more`);
    }
    for (const file of now.filter((file) => !was.includes(file))) {
        problems.push(`${file}: recorded, but not committed`);
    }
    for (const file of was.filter((file) => now.includes(file))) {
        const expected = load(committed, file);
        const actual = load(fresh, file);
        if (file === 'context.json') {
            problems.push(...differences(shapeOf(expected), shapeOf(actual), file));
        } else {
            problems.push(...compareRecording(expected as Recording, actual as Recording, file));
        }
    }
    return problems;
}

const [committed, fresh] = process.argv.slice(2);
if (committed === undefined || fresh === undefined) {
    process.stderr.write('usage: compare-fixtures.ts <committed directory> <fresh directory>\n');
    process.exit(2);
}

const problems = compareDirectories(committed, fresh);
if (problems.length > 0) {
    process.stderr.write(`${problems.join('\n')}\n`);
    process.stderr.write(
        `${String(problems.length)} difference(s): the cache server and the app's recordings disagree.\n` +
            'If the server changed on purpose, run scripts/record-server-fixtures.sh, adapt the app, and commit.\n',
    );
    process.exit(1);
}
process.stdout.write(`the recordings in ${committed} match the server in shape\n`);
