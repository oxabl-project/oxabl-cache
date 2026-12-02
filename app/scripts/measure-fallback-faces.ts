// Measures the four web faces and the system faces that stand in for them while they load, and
// prints the `size-adjust` and metric overrides for the fallback `@font-face` rules in
// `resources/css/app.css`. It then applies the numbers and measures again, and fails when a
// fallback still differs from its face by more than a tenth of a percent. Run it from `app/` in the
// nix shell, after `pnpm install`, whenever a face changes: `pnpm run fonts:measure`.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { chromium } from '@playwright/test';

const SIZE_PX = 1000;
const RESIDUAL_MAX = 0.001;

interface Role {
    readonly name: string;
    /** The face the page loads, and the file it comes from. */
    readonly family: string;
    readonly file: string;
    /** A system face with metrics close to the stand-in's, which the page asks for with `local()`. */
    readonly local: readonly string[];
    readonly probe: string;
}

const FONTS = path.resolve(import.meta.dirname, '../resources/fonts');
const ROLES: readonly Role[] = [
    {
        name: 'IBM Plex Sans Fallback',
        family: 'IBM Plex Sans Variable',
        file: `${FONTS}/ibm-plex-sans-latin-wght-normal.woff2`,
        local: ['Arial', 'Liberation Sans', 'Helvetica'],
        probe: "Sign in with your organisation's identity provider. This cache server has no identity provider for sign-in. A tenant admin registers one and gives it a login client.",
    },
    {
        name: 'Michroma Fallback',
        family: 'Michroma',
        file: `${FONTS}/michroma-latin-400-normal.woff2`,
        local: ['Arial', 'Liberation Sans', 'Helvetica'],
        probe: 'oxabl',
    },
    {
        name: 'IBM Plex Mono Fallback',
        family: 'IBM Plex Mono',
        file: `${FONTS}/ibm-plex-mono-latin-400-normal.woff2`,
        local: ['Courier New', 'Liberation Mono'],
        probe: 'c_6v2k9q3m8x1r4t7w0y5z2b8n4d 0123456789 ed25519:AAAA',
    },
    {
        name: 'Martian Mono Fallback',
        family: 'Martian Mono Chrome',
        file: `${FONTS}/martian-mono-chrome.woff2`,
        local: ['Courier New', 'Liberation Mono'],
        probe: 'SIGN OUT CACHES AUTO LIGHT DARK JOIN REQUESTS',
    },
];

interface Metrics {
    readonly width: number;
    readonly ascent: number;
    readonly descent: number;
}

interface Measured {
    readonly face: Metrics;
    readonly stand: Metrics;
    readonly applied: Metrics;
}

/** The numbers of one `@font-face` rule, as the percentages the CSS takes. */
interface Overrides {
    readonly sizeAdjust: number;
    readonly ascent: number;
    readonly descent: number;
}

function percent(value: number): string {
    return `${(value * 100).toFixed(2)}%`;
}

/** What the fallback rule has to say for its glyphs and its line to land where the face's do. */
function overridesOf(face: Metrics, stand: Metrics): Overrides {
    const sizeAdjust = face.width / stand.width;
    return {
        sizeAdjust,
        ascent: face.ascent / sizeAdjust,
        descent: face.descent / sizeAdjust,
    };
}

function ruleOf(role: Role, overrides: Overrides): string {
    const sources = role.local.map((name) => `local("${name}")`).join(', ');
    return [
        '@font-face {',
        `  font-family: "${role.name}";`,
        `  src: ${sources};`,
        `  size-adjust: ${percent(overrides.sizeAdjust)};`,
        `  ascent-override: ${percent(overrides.ascent)};`,
        `  descent-override: ${percent(overrides.descent)};`,
        '  line-gap-override: 0%;',
        '}',
    ].join('\n');
}

async function measureAll(roles: readonly Role[], rules: readonly string[]): Promise<readonly Measured[]> {
    const executablePath = process.env['OXABL_WEB_CHROMIUM'];
    if (executablePath === undefined || executablePath === '') {
        throw new Error('OXABL_WEB_CHROMIUM is not set: run this inside `nix develop`.');
    }
    const browser = await chromium.launch({ executablePath });
    try {
        const page = await browser.newPage();
        const faces = roles.map((role) => ({
            family: role.family,
            probe: role.probe,
            stand: role.local[0] ?? 'sans-serif',
            name: role.name,
            bytes: [...readFileSync(role.file)],
        }));
        return await page.evaluate(
            async ({ faces: inputs, rules: css, size }) => {
                const style = document.createElement('style');
                style.textContent = css.join('\n');
                document.head.append(style);
                const canvas = document.createElement('canvas').getContext('2d');
                if (canvas === null) {
                    throw new Error('the page has no canvas');
                }
                const metricsOf = (family: string, probe: string): Metrics => {
                    canvas.font = `${String(size)}px "${family}"`;
                    const text = canvas.measureText(probe);
                    return {
                        width: text.width / size,
                        ascent: text.fontBoundingBoxAscent / size,
                        descent: text.fontBoundingBoxDescent / size,
                    };
                };
                const loaded = await Promise.all(
                    inputs.map(async (input) => {
                        const face = new FontFace(input.family, new Uint8Array(input.bytes).buffer);
                        document.fonts.add(await face.load());
                        await document.fonts.load(`${String(size)}px "${input.name}"`);
                    }),
                );
                if (loaded.length !== inputs.length) {
                    throw new Error('a face did not load');
                }
                const results = inputs.map((input) => ({
                    face: metricsOf(input.family, input.probe),
                    stand: metricsOf(input.stand, input.probe),
                    applied: metricsOf(input.name, input.probe),
                }));
                return results;
            },
            { faces, rules, size: SIZE_PX },
        );
    } finally {
        await browser.close();
    }
}

function worstResidual(measured: Measured): number {
    const { face, applied } = measured;
    return Math.max(
        Math.abs(applied.width / face.width - 1),
        Math.abs(applied.ascent / face.ascent - 1),
        Math.abs(applied.descent / face.descent - 1),
    );
}

function describe(role: Role, measured: Measured | undefined): string | null {
    if (measured === undefined) {
        return `${role.name} was not measured`;
    }
    const residual = worstResidual(measured);
    process.stderr.write(`${role.name}: worst difference from the face ${percent(residual)}\n`);
    return residual > RESIDUAL_MAX ? `${role.name} differs from its face` : null;
}

async function main(): Promise<void> {
    const first = await measureAll(ROLES, []);
    const rules = ROLES.map((role, index) => {
        const measured = first[index];
        if (measured === undefined) {
            throw new Error(`${role.name} was not measured`);
        }
        return ruleOf(role, overridesOf(measured.face, measured.stand));
    });
    process.stdout.write(`${rules.join('\n\n')}\n`);
    const second = await measureAll(ROLES, rules);
    const problems = ROLES.map((role, index) => describe(role, second[index])).filter((problem) => problem !== null);
    if (problems.length > 0) {
        throw new Error(problems.join('; '));
    }
}

await main();
