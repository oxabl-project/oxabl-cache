/// <reference types="node" />

// A held write is sent again only to a path of this origin, and the path sent is the one the
// browser's parser resolved. Run with `pnpm run test:scripts`.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { sameOriginPath } from '../resources/js/parts/held-write-url.ts';

const ORIGIN = 'https://app.example.test';

void test('a path of the app, with its query, is followed as it is', () => {
    assert.equal(sameOriginPath('/console/tenants/ten_1/quota', ORIGIN), '/console/tenants/ten_1/quota');
    assert.equal(sameOriginPath('/orgs/acme/billing/plan?x=1', ORIGIN), '/orgs/acme/billing/plan?x=1');
});

void test('an address that resolves to another host, or to a protocol-relative path, is refused', () => {
    for (const url of [
        '//evil.example/x',
        '/\\evil.example/x',
        '/.//evil.example/x',
        '/\t/evil.example/x',
        '/\n/evil.example/x',
        '/%2e/%2e//evil.example',
        'https://evil.example/x',
        'evil.example/x',
        '',
    ]) {
        assert.equal(sameOriginPath(url, ORIGIN), null, JSON.stringify(url));
    }
});
