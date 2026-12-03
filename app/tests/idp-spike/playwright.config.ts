import { defineConfig } from '@playwright/test';

const executablePath = process.env['OXABL_APP_CHROMIUM'];
if (executablePath === undefined || executablePath === '') {
    throw new Error('OXABL_APP_CHROMIUM is not set: run the spike inside `nix develop`.');
}

export default defineConfig({
    testDir: '.',
    testMatch: '**/*.spec.ts',
    timeout: 90_000,
    expect: { timeout: 15_000 },
    fullyParallel: false,
    workers: 1,
    forbidOnly: true,
    retries: 0,
    reporter: [['list']],
    use: {
        browserName: 'chromium',
        launchOptions: { executablePath },
        ignoreHTTPSErrors: true,
        trace: 'off',
        actionTimeout: 15_000,
    },
});
