import { defineConfig } from '@playwright/test';

const executablePath = process.env['OXABL_APP_CHROMIUM'];
if (executablePath === undefined || executablePath === '') {
    throw new Error('OXABL_APP_CHROMIUM is not set: run the tests inside `nix develop`.');
}

/**
 * Each worker's identity provider has a name and an address of its own, and a second name for its
 * token endpoint's origin (tests/browser/support/world.ts).
 */
const IDP_HOSTS = Array.from({ length: 16 }, (_, index) => [
    `MAP idp-${String(index)}.test 10.99.0.${String(10 + index)}`,
    `MAP token.idp-${String(index)}.test 10.99.0.${String(10 + index)}`,
]).flat();

export default defineConfig({
    testDir: 'tests/browser',
    testMatch: '**/*.spec.ts',
    timeout: 30_000,
    expect: { timeout: 10_000 },
    fullyParallel: false,
    forbidOnly: true,
    retries: 0,
    reporter: [['list']],
    use: {
        browserName: 'chromium',
        launchOptions: { executablePath, args: [`--host-resolver-rules=${IDP_HOSTS.join(', ')}`] },
        // The identity providers' certificates come from the tests' own authority.
        ignoreHTTPSErrors: true,
        trace: 'off',
    },
});
