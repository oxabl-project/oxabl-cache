import type { Page } from '@playwright/test';
import { expect, policyTest } from './support/fixtures';
import type { RunningApp } from './support/app';
import type { World } from './support/world';
import { openCache, signIn, signInAsAdmin, signInUrl } from './support/flows';
import { newSubject, signInWith } from './support/members';
import { logIn, mailedLink, signUp, newEmail, verifiedAccount } from './support/accounts';
import { Authenticator, logOut, turnOnTwoFactor } from './support/two_factor';
import { expectFieldError } from './support/fields';
import { invite, newOrganization } from './support/organizations';
import { cachePage, makeOwner, newOwnedCache, requestRow, unlock } from './support/owner';
import { confirmPassword, namePair, openWizard, organizationWithTenant, testSignIn } from './support/wizard';
import { operatorAccount } from './support/console';

const SIZES_PX = new Set(['12px', '14px', '17px', '24px']);
const WEIGHTS = new Set(['400', '500']);
const CHROMA_MAX = 0.02;
/** Elements that carry signal colour: a failed check, a verified or rejected sign-in. */
const SIGNAL = '.notice.error, .verdict-ok, .verdict-error';

interface Finding {
    readonly element: string;
    readonly problem: string;
}

interface Measured {
    readonly element: string;
    readonly signal: boolean;
    readonly hidden: boolean;
    readonly radii: Readonly<Record<string, string>>;
    readonly boxShadow: string;
    readonly fontSize: string;
    readonly fontWeight: string;
    readonly colors: Readonly<Record<string, string>>;
}

const RADIUS_PROPERTIES = [
    'border-top-left-radius',
    'border-top-right-radius',
    'border-bottom-left-radius',
    'border-bottom-right-radius',
];
const COLOR_PROPERTIES = ['color', 'background-color', 'border-top-color', 'outline-color'];

/** What the browser computed for every element under `<body>`. */
async function measureBody(page: Page): Promise<Measured[]> {
    return page.evaluate(
        ({ radiusProperties, colorProperties, signal }) =>
            [...document.body.querySelectorAll('*')]
                .filter((node) => !['SCRIPT', 'STYLE', 'NOSCRIPT'].includes(node.tagName))
                .map((node) => {
                    const style = getComputedStyle(node);
                    const classes = node.getAttribute('class') ?? '';
                    const slot = node.getAttribute('data-slot');
                    return {
                        element: `${node.tagName.toLowerCase()}${slot === null ? '' : `[${slot}]`}${classes === '' ? '' : `.${classes}`}`,
                        signal: node.closest(signal) !== null,
                        hidden: style.display === 'none',
                        radii: Object.fromEntries(
                            radiusProperties.map((property) => [property, style.getPropertyValue(property)]),
                        ),
                        boxShadow: style.boxShadow,
                        fontSize: style.fontSize,
                        fontWeight: style.fontWeight,
                        colors: Object.fromEntries(
                            colorProperties.map((property) => [property, style.getPropertyValue(property)]),
                        ),
                    };
                }),
        { radiusProperties: RADIUS_PROPERTIES, colorProperties: COLOR_PROPERTIES, signal: SIGNAL },
    );
}

/** How far a computed colour is from grey: oklch chroma, the distance of an oklab colour from the grey axis, or the spread of an rgb colour. */
function chromaOf(color: string): number | null {
    const rgb = /^rgba?\((\d+), (\d+), (\d+)(?:, ([\d.]+))?\)$/u.exec(color);
    if (rgb !== null) {
        if (rgb[4] === '0') {
            return 0;
        }
        const channels = [Number(rgb[1]), Number(rgb[2]), Number(rgb[3])];
        return (Math.max(...channels) - Math.min(...channels)) / 255;
    }
    const oklab = /^oklab\([\d.]+ (-?[\d.e-]+) (-?[\d.e-]+)(?: \/ [\d.]+)?\)$/u.exec(color);
    if (oklab !== null) {
        return Math.hypot(Number(oklab[1]), Number(oklab[2]));
    }
    const oklch = /^oklch\([\d.]+ ([\d.]+)/u.exec(color);
    return oklch === null ? null : Number(oklch[1]);
}

function findingsOf(measured: Measured): Finding[] {
    const found: Finding[] = [];
    const report = (problem: string): void => {
        found.push({ element: measured.element, problem });
    };
    for (const [property, radius] of Object.entries(measured.radii)) {
        if (radius !== '0px') {
            report(`${property} ${radius}`);
        }
    }
    if (measured.boxShadow !== 'none') {
        report(`box-shadow ${measured.boxShadow}`);
    }
    if (!measured.hidden && !SIZES_PX.has(measured.fontSize)) {
        report(`font-size ${measured.fontSize}`);
    }
    if (!measured.hidden && !WEIGHTS.has(measured.fontWeight)) {
        report(`font-weight ${measured.fontWeight}`);
    }
    if (!measured.signal) {
        for (const [property, value] of Object.entries(measured.colors)) {
            const chroma = chromaOf(value);
            if (chroma === null || chroma > CHROMA_MAX) {
                report(`${property} ${value}`);
            }
        }
    }
    return found;
}

/** Every element under `<body>` that breaks a law of the design, as it renders in the browser. */
async function lawBreaks(page: Page): Promise<Finding[]> {
    return (await measureBody(page)).flatMap((measured) => findingsOf(measured));
}

const PAGES: readonly (readonly [string, (page: Page, app: RunningApp, world: World) => Promise<void>])[] = [
    [
        'home',
        async (page, app) => {
            await page.goto(app.origin);
            await expect(page.getByRole('heading', { name: 'oxabl-cache' })).toBeVisible();
        },
    ],
    [
        'sign-in',
        async (page, app, world) => {
            await page.goto(signInUrl(app, world));
            await expect(page.getByRole('button', { name: 'Sign in' })).toBeVisible();
        },
    ],
    [
        'caches',
        async (page, app, world) => {
            await signIn(page, app, world);
        },
    ],
    [
        'cache, as a tenant admin and owner',
        async (page, app, world) => {
            const main = world.caches['Monorepo main'];
            await signInWith(page, app, world, [
                { cache: null, scopes: ['tenant:admin'] },
                { cache: main, scopes: ['read', 'cache:admin'] },
            ]);
            await openCache(page);
            await expect(page.getByTestId('cache-toml')).toBeVisible();
        },
    ],
    [
        'cache, as a reader',
        async (page, app, world) => {
            await signIn(page, app, world);
            await openCache(page);
        },
    ],
    [
        'sign-in settings',
        async (page, app, world) => {
            await signInAsAdmin(page, app, world);
            await page.goto(`${app.origin}/settings/sign-in`);
            await expect(page.getByRole('button', { name: 'Add policy' })).toBeVisible();
        },
    ],
    [
        'error',
        async (page, app) => {
            await page.goto(`${app.origin}/nothing-here`);
            await expect(page.getByText('404')).toBeVisible();
        },
    ],
    [
        'cache, as an owner checking a join request',
        async (page, app, world) => {
            const { cache } = await newOwnedCache(page, app, world);
            const passphrase = await makeOwner(page, app, cache);
            const dave = newSubject();
            await world.fileJoinRequest(dave, cache);
            await page.goto(cachePage(app, cache));
            await unlock(page, passphrase);
            await expect(requestRow(page, dave)).toContainText('verified');
        },
    ],
    [
        'cache, as an owner whose vault needs a re-pin',
        async (page, app, world) => {
            const { cache } = await newOwnedCache(page, app, world);
            const passphrase = await makeOwner(page, app, cache);
            await world.setClientId('3f2c1d4e-8a7b-4c6d-9e0f-1a2b3c4d5e6f');
            await page.goto(cachePage(app, cache));
            await unlock(page, passphrase);
            await page.getByLabel('Loopback client id from the identity provider').fill('another-client');
            await expect(page.locator('[data-state=still-differs]')).toBeVisible();
        },
    ],
    [
        'caches, menu panel open',
        async (page, app, world) => {
            await page.setViewportSize({ width: 390, height: 844 });
            await signIn(page, app, world);
            await page.getByRole('button', { name: 'Open menu' }).click();
            await expect(page.getByRole('dialog', { name: 'Site menu' })).toBeVisible();
        },
    ],
];

/** The pages of the hosted service's accounts, on the hosted app. */
const HOSTED_PAGES: readonly (readonly [string, (page: Page, app: RunningApp, world: World) => Promise<void>])[] = [
    [
        'hosted home',
        async (page, app) => {
            await page.goto(app.origin);
            await expect(page.getByRole('link', { name: 'Sign up' })).toBeVisible();
        },
    ],
    [
        'sign-up, with a refused form',
        async (page, app) => {
            await page.goto(`${app.origin}/sign-up`);
            await page.getByLabel('Name').fill('Ada');
            await page.getByLabel('Email').fill(newEmail());
            await page.getByLabel('Password', { exact: true }).fill('too short');
            await page.getByLabel('The password again').fill('too short');
            await page.getByRole('button', { name: 'Sign up' }).click();
            await expect(page.locator('[data-slot=field-error]').filter({ hasText: /\S/u })).toBeVisible();
        },
    ],
    [
        'log-in',
        async (page, app) => {
            await page.goto(`${app.origin}/log-in`);
            await expect(page.getByRole('link', { name: 'Log in with GitHub' })).toBeVisible();
        },
    ],
    [
        'forgot password',
        async (page, app) => {
            await page.goto(`${app.origin}/forgot-password`);
            await expect(page.getByRole('button', { name: 'Send the link' })).toBeVisible();
        },
    ],
    [
        'reset password, without a link',
        async (page, app) => {
            await page.goto(`${app.origin}/reset-password`);
            await expect(page.getByRole('alert')).toBeVisible();
        },
    ],
    [
        'verify email',
        async (page, app) => {
            await signUp(page, app, newEmail());
        },
    ],
    [
        'account',
        async (page, app) => {
            await verifiedAccount(page, app);
        },
    ],
    [
        'confirm password',
        async (page, app) => {
            await verifiedAccount(page, app);
            await page.goto(`${app.origin}/confirm-password`);
            await expect(page.getByRole('button', { name: 'Confirm' })).toBeVisible();
        },
    ],
    [
        'organizations, with none',
        async (page, app) => {
            await verifiedAccount(page, app);
            await page.goto(`${app.origin}/orgs`);
            await expect(page.locator('[data-state=no-organization]')).toBeVisible();
        },
    ],
    [
        'new organization, with a refused form',
        async (page, app) => {
            await verifiedAccount(page, app);
            await page.goto(`${app.origin}/orgs/create`);
            await page.getByLabel('Name').fill('x'.repeat(101));
            await page.getByRole('button', { name: 'Create the organization' }).click();
            await expect(page.locator('[data-slot=field-error]').filter({ hasText: /\S/u })).toBeVisible();
        },
    ],
    [
        'organization',
        async (page, app) => {
            await verifiedAccount(page, app);
            await newOrganization(page, app, 'Style Works');
            await expect(page.locator('[data-state=no-tenant]')).toBeVisible();
        },
    ],
    [
        'members',
        async (page, app) => {
            await verifiedAccount(page, app);
            const id = await newOrganization(page, app, 'Style Works');
            await page.goto(`${app.origin}/orgs/${id}/members`);
            await expect(page.getByRole('button', { name: /^Leave / })).toBeVisible();
        },
    ],
    [
        'invitations, with one waiting',
        async (page, app) => {
            await verifiedAccount(page, app);
            const id = await newOrganization(page, app, 'Style Works');
            await invite(page, app, id, newEmail(), 'billing');
            await expect(page.getByRole('button', { name: /^Revoke / })).toBeVisible();
        },
    ],
    [
        'audit log',
        async (page, app) => {
            await verifiedAccount(page, app);
            const id = await newOrganization(page, app, 'Style Works');
            await page.goto(`${app.origin}/orgs/${id}/audit-log`);
            await expect(page.getByRole('cell', { name: 'Created the organization' })).toBeVisible();
        },
    ],
    [
        'notices',
        async (page, app) => {
            await verifiedAccount(page, app);
            const id = await newOrganization(page, app, 'Style Works');
            await page.goto(`${app.origin}/orgs/${id}/notices`);
            await expect(page.getByRole('checkbox', { name: 'Suspension' })).toBeDisabled();
        },
    ],
    [
        'billing',
        async (page, app) => {
            await verifiedAccount(page, app);
            const id = await newOrganization(page, app, 'Style Works');
            await page.goto(`${app.origin}/orgs/${id}/billing`);
            await expect(page.getByRole('button', { name: 'Choose Team' })).toBeVisible();
        },
    ],
    [
        'invitation, for another email',
        async (page, app) => {
            await verifiedAccount(page, app);
            const id = await newOrganization(page, app, 'Style Works');
            await invite(page, app, id, newEmail(), 'member');
            await page.goto(await mailedLink(app, 'invitations'));
            await expect(page.locator('[data-state=wrong-account]')).toBeVisible();
        },
    ],
    [
        'organization sign-in, before the identity provider is set up',
        async (page, app) => {
            await verifiedAccount(page, app);
            const id = await newOrganization(page, app, 'Style Works');
            await page.goto(`${app.origin}/orgs/${id}/sign-in`);
            await expect(page.locator('[data-state=no-tenant]')).toBeVisible();
        },
    ],
    [
        'identity provider wizard, with a refused pair',
        async (page, app) => {
            await openWizard(page, app);
            await page.getByLabel('Identity provider', { exact: true }).selectOption('entra');
            await page.getByLabel('Issuer', { exact: true }).fill('http://idp.example.test');
            await page.getByLabel('Client id', { exact: true }).fill('a client');
            await page.getByRole('button', { name: 'Continue to the test sign-in' }).click();
            await expect(page.locator('[data-slot=field-error]').filter({ hasText: /\S/u })).toHaveCount(2);
        },
    ],
    [
        'identity provider wizard, at the test sign-in',
        async (page, app, world) => {
            await openWizard(page, app);
            await namePair(page, world);
        },
    ],
    [
        'identity provider wizard, at the preview',
        async (page, app, world) => {
            await openWizard(page, app);
            await testSignIn(page, world, await namePair(page, world), 'style-owner');
        },
    ],
    [
        'identity provider wizard, done',
        async (page, app, world) => {
            await openWizard(page, app);
            await testSignIn(page, world, await namePair(page, world), 'style-owner');
            await page.getByRole('button', { name: 'Create the tenant' }).click();
            await expect(page.locator('[data-state=done]')).toBeVisible();
        },
    ],
    [
        'organization deletion',
        async (page, app) => {
            await verifiedAccount(page, app);
            const id = await newOrganization(page, app, 'Style Works');
            await confirmPassword(page, app);
            await page.goto(`${app.origin}/orgs/${id}/deletion`);
            await expect(page.locator('[data-state=without-tenant]')).toBeVisible();
        },
    ],
    [
        'organization home, with its usage read',
        async (page, app, world) => {
            const id = await organizationWithTenant(page, app, world);
            app.command(['usage:read']);
            await page.goto(`${app.origin}/orgs/${id}`);
            await expect(page.locator('[data-state=read]')).toBeVisible();
        },
    ],
    [
        'two-factor setup, with its QR code',
        async (page, app) => {
            await verifiedAccount(page, app);
            await confirmPassword(page, app);
            await page.goto(`${app.origin}/account/two-factor`);
            await page.getByRole('button', { name: 'Set up two-factor sign-in' }).click();
            await expect(page.getByRole('img', { name: 'QR code of the key' })).toBeVisible();
        },
    ],
    [
        'recovery codes',
        async (page, app) => {
            await verifiedAccount(page, app);
            await page.goto(`${app.origin}/account/two-factor`);
            await confirmPassword(page, app);
            await page.goto(`${app.origin}/account/two-factor`);
            await page.getByRole('button', { name: 'Set up two-factor sign-in' }).click();
            const secret = (await page.locator('[data-state=secret]').textContent()) ?? '';
            await page.getByLabel('Code from the app').fill(await new Authenticator(secret).code());
            await page.getByRole('button', { name: 'Turn on' }).click();
            await expect(page.locator('[data-state=recovery-codes]')).toBeVisible();
        },
    ],
    [
        'two-factor sign-in, with a wrong code',
        async (page, app) => {
            const email = await verifiedAccount(page, app);
            await turnOnTwoFactor(page, app);
            await logOut(page, app);
            await logIn(page, app, email);
            await page.getByLabel('Code', { exact: true }).fill('000000');
            await page.getByRole('button', { name: 'Continue' }).click();
            await expectFieldError(page, 'Code', 'The code is wrong.');
        },
    ],
    [
        'operator console, the tenants',
        async (page, app) => {
            await operatorAccount(page, app);
            await page.goto(`${app.origin}/console`);
            await expect(page.locator('[data-state=pages]')).toBeVisible();
        },
    ],
    [
        'operator console, one tenant',
        async (page, app, world) => {
            const tenant = await world.newTenant(`style-${String(Date.now())}`);
            await operatorAccount(page, app);
            await page.goto(`${app.origin}/console/tenants/${tenant}`);
            await expect(page.getByRole('button', { name: 'Suspend the tenant' })).toBeVisible();
        },
    ],
    [
        'operator console, health',
        async (page, app) => {
            await operatorAccount(page, app);
            await page.goto(`${app.origin}/console/health`);
            await expect(page.locator('[data-check=endpoint]')).toBeVisible();
        },
    ],
    [
        'organization home, being deleted',
        async (page, app, world) => {
            const id = await organizationWithTenant(page, app, world);
            await page.goto(`${app.origin}/orgs/${id}/deletion`);
            await page.getByLabel("The organization's name").fill('Wizard Works');
            await page.getByRole('button', { name: 'Delete the organization' }).click();
            await expect(page.locator('[data-state=deleting]')).toBeVisible();
        },
    ],
];

for (const scheme of ['light', 'dark'] as const) {
    for (const [name, open] of HOSTED_PAGES) {
        policyTest(
            `the ${name} page keeps the laws of the design in the ${scheme} theme`,
            async ({ page, hostedApp, world }) => {
                await page.emulateMedia({ colorScheme: scheme });
                await open(page, hostedApp, world);
                expect(await lawBreaks(page)).toEqual([]);
            },
        );
    }
    for (const [name, open] of PAGES) {
        policyTest(
            `the ${name} page keeps the laws of the design in the ${scheme} theme`,
            async ({ page, app, world }) => {
                await page.emulateMedia({ colorScheme: scheme });
                await open(page, app, world);
                expect(await lawBreaks(page)).toEqual([]);
            },
        );
    }
}
