import { defineConfig } from '@playwright/test';

const executablePath = process.env['OXABL_APP_CHROMIUM'];
if (executablePath === undefined || executablePath === '') {
    throw new Error('OXABL_APP_CHROMIUM is not set: run the harness inside `nix develop`.');
}

export default defineConfig({
    testDir: '.',
    testMatch: '**/*.spec.ts',
    timeout: 240_000,
    expect: { timeout: 15_000 },
    fullyParallel: false,
    workers: 1,
    forbidOnly: true,
    retries: 0,
    reporter: [['list']],
    use: {
        browserName: 'chromium',
        launchOptions: { executablePath },
        trace: 'off',
        screenshot: 'only-on-failure',
        actionTimeout: 20_000,
    },
});
