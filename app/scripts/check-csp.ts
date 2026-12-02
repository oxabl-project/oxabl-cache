/// <reference types="node" />

// Fails when the owner worker or the root view could not run under the app's Content-Security-Policy:
// the worker must have no package or external module, no HTML string write, no eval and no storage;
// every script in the root view must carry the request's nonce.
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';

const APP_ROOT = path.resolve(import.meta.dirname, '..');
const BUILD_ROOT = path.join(APP_ROOT, 'public/build');
const MANIFEST = path.join(BUILD_ROOT, 'manifest.json');
const OWNER_ENTRY = path.join(APP_ROOT, 'resources/js/owner/worker.ts');
const ROOT_VIEW = path.join(APP_ROOT, 'resources/views/app.html');

const FORBIDDEN_CODE: readonly (readonly [RegExp, string])[] = [
    [/\binnerHTML\b/u, 'uses innerHTML'],
    [/\bouterHTML\b/u, 'uses outerHTML'],
    [/\binsertAdjacentHTML\b/u, 'calls insertAdjacentHTML'],
    [/\beval\b/u, 'uses eval'],
    [/\bnew\s+Function\b/u, 'constructs a Function from text'],
    [/\bdocument\s*\.\s*cookie\b/u, 'uses document.cookie'],
    [/\blocalStorage\b/u, 'uses localStorage'],
    [/\bsessionStorage\b/u, 'uses sessionStorage'],
    [/\bindexedDB\b/u, 'uses indexedDB'],
];

const TAG = /<\s*([a-zA-Z][\w:-]*)((?:\s+[^\s"'<>/=]+(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s"'<>]+))?)*)\s*\/?>/gu;
const ATTRIBUTE = /([^\s"'<>/=]+)(?:\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'<>]+)))?/gu;

interface ManifestEntry {
    readonly file?: string;
    readonly src?: string;
    readonly assets?: readonly string[];
}

function relative(file: string): string {
    return path.relative(APP_ROOT, file);
}

function listFiles(root: string): string[] {
    if (!existsSync(root)) {
        return [];
    }
    const files: string[] = [];
    const pending = [root];
    for (const directory of pending) {
        for (const entry of readdirSync(directory)) {
            const file = path.join(directory, entry);
            if (statSync(file).isDirectory()) {
                pending.push(file);
            } else {
                files.push(file);
            }
        }
    }
    return files;
}

function attributesOf(source: string): Map<string, string> {
    const found = new Map<string, string>();
    for (const match of source.matchAll(ATTRIBUTE)) {
        found.set((match[1] ?? '').toLowerCase(), match[2] ?? match[3] ?? match[4] ?? '');
    }
    return found;
}

/** Every module address the built worker loads, including a bare package and an external URL. */
function importsIn(code: string): string[] {
    const found = new Set<string>();
    const patterns = [
        /\bimport\s+(?!type\b)(?:[^;"']*?\s+from\s+)?["']([^"']+)["']/gu,
        /\bexport\s+[^;"']*?\s+from\s+["']([^"']+)["']/gu,
        /\bimport\s*\(\s*["']([^"']+)["']\s*\)/gu,
        /\bimportScripts\s*\(\s*["']([^"']+)["']/gu,
    ];
    for (const pattern of patterns) {
        for (const match of code.matchAll(pattern)) {
            if (match[1] !== undefined) {
                found.add(match[1]);
            }
        }
    }
    return [...found];
}

/** Imports in the worker's source graph, so a package bundled into the worker is still caught. */
function sourceImportsIn(file: string): string[] {
    const code = readFileSync(file, 'utf8');
    const found = new Set<string>();
    const patterns = [
        /\bimport\s+(?!type\b)(?:[^;"']*?\s+from\s+)?["']([^"']+)["']/gu,
        /\bexport\s+[^;"']*?\s+from\s+["']([^"']+)["']/gu,
        /\bimport\s*\(\s*["']([^"']+)["']\s*\)/gu,
    ];
    for (const pattern of patterns) {
        for (const match of code.matchAll(pattern)) {
            if (match[1] !== undefined) {
                found.add(match[1]);
            }
        }
    }
    return [...found];
}

function localModule(from: string, specifier: string): string | undefined {
    const clean = specifier.split('?')[0] ?? specifier;
    if (!clean.startsWith('.') && !clean.startsWith('/')) {
        return undefined;
    }
    const base = clean.startsWith('/') ? path.join(APP_ROOT, clean) : path.resolve(path.dirname(from), clean);
    for (const candidate of [base, `${base}.ts`, `${base}.tsx`, `${base}.js`, `${base}.mjs`]) {
        if (existsSync(candidate) && statSync(candidate).isFile()) {
            return candidate;
        }
    }
    return undefined;
}

function workerBundles(manifest: Record<string, ManifestEntry>): string[] {
    const workers = new Set<string>();
    for (const entry of Object.values(manifest)) {
        for (const asset of entry.assets ?? []) {
            if (/^worker[^/]*\.js$/u.test(path.basename(asset))) {
                workers.add(path.join(BUILD_ROOT, asset));
            }
        }
    }
    if (workers.size === 0) {
        for (const file of listFiles(path.join(BUILD_ROOT, 'assets'))) {
            if (/^worker[^/]*\.js$/u.test(path.basename(file))) {
                workers.add(file);
            }
        }
    }
    return [...workers];
}

function checkWorkerCode(file: string, problems: string[]): void {
    const code = readFileSync(file, 'utf8');
    for (const [pattern, rule] of FORBIDDEN_CODE) {
        if (pattern.test(code)) {
            problems.push(`${relative(file)}: owner worker ${rule}`);
        }
    }
}

function checkWorkerImports(
    file: string,
    manifest: Record<string, ManifestEntry>,
    problems: string[],
    checked: Set<string>,
): void {
    if (checked.has(file)) {
        return;
    }
    checked.add(file);

    for (const specifier of importsIn(readFileSync(file, 'utf8'))) {
        if (!specifier.startsWith('.') && !specifier.startsWith('/')) {
            problems.push(`${relative(file)}: owner worker imports package or external module "${specifier}"`);
            continue;
        }
        const imported = localModule(file, specifier);
        if (imported === undefined || !imported.startsWith(`${BUILD_ROOT}${path.sep}`)) {
            problems.push(`${relative(file)}: owner worker imports missing or outside module "${specifier}"`);
            continue;
        }
        const builtName = path.relative(BUILD_ROOT, imported);
        const fromPackage = Object.values(manifest).some(
            (entry) => entry.file === builtName && entry.src?.includes('node_modules/'),
        );
        if (fromPackage) {
            problems.push(`${relative(file)}: owner worker imports package module "${specifier}"`);
            continue;
        }
        checkWorkerCode(imported, problems);
        checkWorkerImports(imported, manifest, problems, checked);
    }
}

function checkSourceGraph(file: string, problems: string[], checked: Set<string>): void {
    if (checked.has(file)) {
        return;
    }
    checked.add(file);

    for (const specifier of sourceImportsIn(file)) {
        const imported = localModule(file, specifier);
        if (imported === undefined) {
            if (!specifier.startsWith('.') && !specifier.startsWith('/')) {
                problems.push(`${relative(file)}: owner worker imports package "${specifier}"`);
            }
            continue;
        }
        if (imported.includes(`${path.sep}node_modules${path.sep}`)) {
            problems.push(`${relative(file)}: owner worker imports package "${specifier}"`);
            continue;
        }
        if (/\.(?:js|mjs|ts|tsx)$/u.test(imported)) {
            checkSourceGraph(imported, problems, checked);
        }
    }
}

function checkRootView(problems: string[]): void {
    if (!existsSync(ROOT_VIEW)) {
        problems.push(`${relative(ROOT_VIEW)}: the root view is missing`);
        return;
    }
    const template = readFileSync(ROOT_VIEW, 'utf8').replaceAll(/<!--[\s\S]*?-->/gu, '');
    for (const match of template.matchAll(TAG)) {
        if ((match[1] ?? '').toLowerCase() !== 'script') {
            continue;
        }
        const attributes = attributesOf(match[2] ?? '');
        const nonce = attributes.get('nonce');
        if (nonce === undefined) {
            problems.push(`${relative(ROOT_VIEW)}: a <script> has no nonce`);
        } else if (!/csp_nonce\s*\(\s*\)/u.test(nonce)) {
            problems.push(`${relative(ROOT_VIEW)}: a <script> nonce must be {{ csp_nonce() }}`);
        }
    }
}

function main(): void {
    const problems: string[] = [];
    if (!existsSync(MANIFEST)) {
        problems.push(`${relative(MANIFEST)}: missing; run pnpm run build first`);
    } else {
        const manifest = JSON.parse(readFileSync(MANIFEST, 'utf8')) as Record<string, ManifestEntry>;
        const workers = workerBundles(manifest);
        if (workers.length === 0) {
            problems.push(`${relative(BUILD_ROOT)}: the owner worker bundle was not found`);
        }
        const checked = new Set<string>();
        for (const worker of workers) {
            checkWorkerCode(worker, problems);
            checkWorkerImports(worker, manifest, problems, checked);
        }
    }

    if (!existsSync(OWNER_ENTRY)) {
        problems.push(`${relative(OWNER_ENTRY)}: the owner worker entry is missing`);
    } else {
        checkSourceGraph(OWNER_ENTRY, problems, new Set());
    }
    checkRootView(problems);

    if (problems.length > 0) {
        for (const problem of problems) {
            process.stderr.write(`${problem}\n`);
        }
        process.stderr.write(`${String(problems.length)} CSP problem(s)\n`);
        process.exitCode = 1;
        return;
    }
    process.stdout.write(`CSP check passed for the owner worker and ${relative(ROOT_VIEW)}\n`);
}

main();
