import type { ReactNode } from 'react';
import { LOGIN_MIN_CLIENT } from './CacheTomlPanel';

const DOCS = 'https://github.com/oxabl-project/oxabl-cache/blob/main/docs/start';
export const INSTALL_COMMAND =
    'cargo install --locked --git https://github.com/oxabl-project/oxabl-cache oxabl-cache-cli';

/** Where the person is: no cache yet, a cache without its first owner, or a cache with a roster. */
export type GuideStage = 'no-cache' | 'no-owner' | 'owned';

function Doc({ page, children }: { page: string; children: ReactNode }) {
    return (
        <a href={`${DOCS}/${page}`} rel="noreferrer">
            {children}
        </a>
    );
}

function Command({ text }: { text: string }) {
    return (
        <pre tabIndex={0} className="overflow-x-auto">
            <code>{text}</code>
        </pre>
    );
}

/** The command that signs a tenant admin in with no repository: the server and the tenant name it. */
export function loginCommand(server: string | null, tenant: string | null): string {
    return `oxabl-cache login --server ${server ?? '<server url>'} --tenant ${tenant ?? '<tenant id>'}`;
}

/**
 * What a tenant admin does from a new cache to people and CI using it, in order. `settings` is the
 * sign-in settings page, a full page load: its policy names the tenant's issuers. `server` and
 * `tenant` fill in the commands that name them, where the page knows them.
 */
export default function FirstCacheGuide({
    stage,
    settings,
    server,
    tenant,
}: {
    stage: GuideStage;
    settings: string;
    server: string | null;
    tenant: string | null;
}) {
    return (
        <ol className="flex max-w-3xl list-decimal flex-col gap-4 pl-6" data-testid="first-cache-guide">
            <li data-step="owner">
                {stage === 'no-cache' && (
                    <>
                        Create a cache with the form on this page. You sign in again, and the cache's page makes you its
                        first owner: this browser makes the owner key and keeps it in a vault under a passphrase.
                    </>
                )}
                {stage === 'no-owner' && <>Make the first owner in the Owner key panel above.</>}
                {stage === 'owned' && <>The cache has a roster, with its first owner.</>}
            </li>
            <li data-step="cache-toml">
                Commit <code>.oxabl/cache.toml</code> at the repository root, once the first roster is published: the
                cache's page shows the file. It holds no secret; every command reads the server, the tenant and the
                sign-in from it. Its <code>[login]</code> table needs <code>oxabl-cache-client</code> {LOGIN_MIN_CLIENT}{' '}
                or later, and an older client, such as an <code>oxabl</code> release that embeds one, turns the remote
                cache off: the page also offers the file without the table.
            </li>
            <li data-step="cli">
                <p>
                    Get the command line, <code>oxabl-cache</code>. No release ships it yet: build it with Rust 1.99 or
                    later.
                </p>
                <Command text={INSTALL_COMMAND} />
                <p>
                    To work on the tenant from a terminal before a repository pins this cache (its caches, issuers and
                    access policies), sign in as a tenant admin. It needs no <code>.oxabl/cache.toml</code>: the server
                    and the tenant name the sign-in, and the server names the identity provider.
                </p>
                <Command text={loginCommand(server, tenant)} />
            </li>
            <li data-step="join">
                <p>
                    In a clone of the repository, join from your computer. The command makes this computer's identity,
                    signs you in through the browser and files a join request. Approve it as a developer in the Join
                    requests panel of the cache's page. When its 12-hour session ends, <code>oxabl-cache login</code>{' '}
                    signs the command line in again.
                </p>
                <Command text="oxabl-cache join" />
            </li>
            <li data-step="build">
                <p>
                    Check the cache, then build. <code>status</code> shows the cache on, in developer mode, with your
                    role; your builds then write your own entries (<Doc page="developer.md">developer guide</Doc>).
                </p>
                <Command text="oxabl-cache status" />
            </li>
            <li data-step="people">
                Let people join. On <a href={settings}>sign-in settings</a>, add an access policy that gives a group{' '}
                <code>read</code> and <code>write:personal</code> on the cache. Each person runs{' '}
                <code>oxabl-cache join</code> in the clone, and you approve them on the cache's page (
                <Doc page="owner.md#let-people-join-by-group">owner guide</Doc>).
            </li>
            <li data-step="ci">
                <p>
                    Connect CI: <code>oxabl-cache onboard ci</code> makes a member that writes for the main branch and a
                    read-only one for pull requests (<Doc page="ci.md">CI guide</Doc>). It signs with an owner identity
                    file on the computer that runs it. The owner key this page makes stays in its vault, so a cache
                    whose owners were all made here cannot run it yet.
                </p>
            </li>
        </ol>
    );
}
