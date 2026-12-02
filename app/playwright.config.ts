import { defineConfig } from '@playwright/test';

const executablePath = process.env['OXABL_APP_CHROMIUM'];
if (executablePath === undefined || executablePath === '') {
    throw new Error('OXABL_APP_CHROMIUM is not set: run the tests inside `nix develop`.');
}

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
        launchOptions: { executablePath },
        trace: 'off',
    },
});
