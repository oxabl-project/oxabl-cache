/// <reference types="node" />

// The shape comparison must go red for every kind of change a server can make to an answer, and
// stay green for changes of value. It runs the script as the CI job does. Run with `pnpm run test:scripts`.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { after, test } from 'node:test';

const roots: string[] = [];
after(() => {
    for (const root of roots) {
        rmSync(root, { recursive: true, force: true });
    }
});

const SCRIPT = path.join(import.meta.dirname, 'compare-fixtures.ts');

/** The lines the script reports for two directories; none when it exits 0. */
function compareDirectories(committed: string, fresh: string): string[] {
    const run = spawnSync(process.execPath, ['--experimental-strip-types', SCRIPT, committed, fresh], {
        encoding: 'utf8',
    });
    const lines = run.stderr.split('\n').filter((line) => line !== '');
    const summary = lines.findIndex((line) => /^\d+ difference\(s\)/u.test(line));
    assert.equal(run.status, summary === -1 ? 0 : 1, run.stderr);
    return summary === -1 ? [] : lines.slice(0, summary);
}

interface Call {
    readonly status?: number;
    readonly path?: string;
    readonly headers?: Record<string, string>;
    readonly body?: unknown;
    readonly body_base64?: string;
}

function recordings(files: Record<string, Call>): string {
    const directory = mkdtempSync(path.join(tmpdir(), 'oxabl-shape-'));
    roots.push(directory);
    mkdirSync(directory, { recursive: true });
    for (const [name, call] of Object.entries(files)) {
        const recording = {
            method: 'GET',
            path: '/v1/me',
            status: 200,
            headers: { 'content-type': 'application/json' },
            ...call,
        };
        writeFileSync(path.join(directory, `${name}.json`), JSON.stringify(recording));
    }
    return directory;
}

const ME = {
    tenant: 't_440ettxdp8dsa7jskv2kfn41ss',
    tenant_admin: false,
    caches: [{ id: 'c_2rmt3gxtn1agbnypz3rdgsbvar', quota: { hard_bytes: 10, live_bytes: 0 }, scopes: ['read'] }],
};

function problemsWith(change: Call): string[] {
    return compareDirectories(recordings({ me: { body: ME } }), recordings({ me: { body: ME, ...change } }));
}

void test('shape comparison: match when only values differ', () => {
    const other = {
        tenant: 't_0000000000000000000000000z',
        tenant_admin: true,
        caches: [
            { id: 'c_0000000000000000000000000z', quota: { hard_bytes: 99, live_bytes: 7 }, scopes: ['read', 'x'] },
            { id: 'c_1000000000000000000000000z', quota: { hard_bytes: 1, live_bytes: 1 }, scopes: [] },
        ],
    };
    assert.deepEqual(problemsWith({ body: other, path: '/v1/caches/c_0000000000000000000000000z' }), [
        'me.json: route was /v1/me, now /v1/caches/<id>',
    ]);
    assert.deepEqual(problemsWith({ body: other }), []);
});

void test('shape comparison: a usage read in another month is the same route', () => {
    const read = (month: string) => recordings({ usage: { path: `/admin/v1/usage?month=${month}`, body: {} } });
    assert.deepEqual(compareDirectories(read('2026-12'), read('2027-01')), []);
    assert.deepEqual(
        compareDirectories(read('2026-12'), recordings({ usage: { path: '/admin/v1/usage', body: {} } })),
        ['usage.json: route was /admin/v1/usage?month=<month>, now /admin/v1/usage'],
    );
});

void test('shape comparison: name a member that was renamed', () => {
    const renamed = { ...ME, tenant_admin: undefined, is_admin: false };
    assert.deepEqual(problemsWith({ body: renamed }), [
        'me.json: $.is_admin: added (boolean)',
        'me.json: $.tenant_admin: dropped (was boolean)',
    ]);
});

void test('shape comparison: name a member deep in a list that changed its type', () => {
    const retyped = { ...ME, caches: [{ ...ME.caches[0], quota: { hard_bytes: '10', live_bytes: 0 } }] };
    assert.deepEqual(problemsWith({ body: retyped }), ['me.json: $.caches[].quota.hard_bytes: was number, now string']);
});

void test('shape comparison: name a member that a list element dropped', () => {
    const dropped = { ...ME, caches: [{ id: ME.caches[0]?.id, scopes: ['read'] }] };
    assert.deepEqual(problemsWith({ body: dropped }), ['me.json: $.caches[].quota: dropped (was object)']);
});

void test('shape comparison: notice a member that a list stops carrying in some elements', () => {
    const first = ME.caches[0];
    const mixed = { ...ME, caches: [first, { id: first?.id, scopes: [] }] };
    assert.deepEqual(problemsWith({ body: mixed }), ['me.json: $.caches[].quota: was always there, now sometimes']);
});

void test('shape comparison: notice a status, a header and a body kind that changed', () => {
    assert.deepEqual(problemsWith({ status: 201 }), ['me.json: status was 200, now 201']);
    assert.deepEqual(problemsWith({ headers: { 'content-type': 'text/plain' } }), [
        'me.json: content-type was application/json, now text/plain',
    ]);
    assert.deepEqual(problemsWith({ body: undefined, body_base64: 'T1hSUwEA' }), [
        'me.json: body was json, now binary',
    ]);
    const binary = (encoded: string): string => recordings({ roster: { body_base64: encoded } });
    assert.deepEqual(compareDirectories(binary('T1hSUwEAAAAA'), binary('T1hSUwEAdGhl')), []);
    assert.deepEqual(compareDirectories(binary('T1hSUwEAAAAA'), binary('T1hSUwIAAAAA')), [
        'roster.json: binary prefix was 4f5852530100, now 4f5852530200',
    ]);
});

void test('shape comparison: keep the code and the reason of an error', () => {
    const error = (reason: string): Call => ({
        status: 409,
        body: { error: { code: 'conflict', message: 'x', reason, retryable: false } },
    });
    const was = recordings({ refused: error('vault_version') });
    assert.deepEqual(compareDirectories(was, recordings({ refused: error('vault_version') })), []);
    assert.deepEqual(compareDirectories(was, recordings({ refused: error('stale') })), [
        'refused.json: $.error.reason: was string "vault_version", now string "stale"',
    ]);
});

void test('shape comparison: notice a list that was empty', () => {
    const empty = recordings({ me: { body: { ...ME, caches: [] } } });
    assert.deepEqual(compareDirectories(recordings({ me: { body: ME } }), empty), [
        'me.json: $.caches: was not empty, now empty',
    ]);
});

void test('shape comparison: notice a recording that is missing or new, and an empty directory', () => {
    const one = recordings({ me: { body: ME } });
    const two = recordings({ me: { body: ME }, extra: { body: {} } });
    assert.deepEqual(compareDirectories(two, one), ['extra.json: not recorded any more']);
    assert.deepEqual(compareDirectories(one, two), ['extra.json: recorded, but not committed']);
    const nothing = recordings({});
    assert.deepEqual(compareDirectories(one, nothing), [`${nothing}: no recordings`, 'me.json: not recorded any more']);
});
