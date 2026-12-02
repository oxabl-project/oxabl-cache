import DataTable from './DataTable';
import { formatInstant, formatRelative } from './format';
import Panel, { Gated, NEEDS_TENANT_ADMIN, type PanelState } from './Panel';

export interface OwnerKeyRow {
    text: string;
    hex: string;
}

export interface TokenRow {
    id: string;
    name: string;
    principal: string;
    grants: string;
    expires_at: number;
    revoked_at: number | null;
}

export interface UserRow {
    label: string;
    issuer: string;
    subject: string;
    access: string | null;
    disabled_at: number | null;
}

export interface GrantRow {
    principal: string;
    covers: string;
    scopes: string;
}

export interface IssuerRow {
    issuer: string;
    shape: string;
    created_at: number;
}

export interface PolicyRow {
    name: string;
    issuer: string;
    claims: string;
    grants: string;
}

export interface TenantPanelData {
    owner_keys: PanelState<OwnerKeyRow[]> | null;
    tokens: PanelState<TokenRow[]> | null;
    users: PanelState<UserRow[]> | null;
    grants: PanelState<GrantRow[]> | null;
    issuers: PanelState<IssuerRow[]> | null;
    policies: PanelState<PolicyRow[]> | null;
}

const code = (text: string) => <code>{text}</code>;

function expiry(token: TokenRow, now: number) {
    if (token.revoked_at !== null) {
        return `revoked ${formatInstant(token.revoked_at)}`;
    }
    const relative = token.expires_at <= now ? 'expired' : formatRelative(token.expires_at, now);

    return (
        <span>
            <time dateTime={new Date(token.expires_at * 1000).toISOString()}>{formatInstant(token.expires_at)}</time>
            {` (${relative})`}
        </span>
    );
}

/** The panels a tenant admin reads: keys, tokens, users, grants, issuers and workload policies. */
export default function TenantPanels({ data, now }: { data: TenantPanelData; now: number }) {
    return (
        <>
            <Panel id="owner-keys" title="Owner public keys">
                <Gated state={data.owner_keys} needs={NEEDS_TENANT_ADMIN}>
                    {(keys) => (
                        <DataTable
                            caption="Owner public keys"
                            empty="No owner key is registered yet."
                            rows={keys}
                            rowKey={(key) => key.hex}
                            columns={[
                                { heading: 'Public key', cell: (key) => code(key.text) },
                                { heading: 'Hex', cell: (key) => code(key.hex) },
                            ]}
                        />
                    )}
                </Gated>
            </Panel>
            <Panel id="tokens" title="Tokens">
                <Gated state={data.tokens} needs={NEEDS_TENANT_ADMIN}>
                    {(tokens) => (
                        <DataTable
                            caption="Tokens"
                            empty="No token reaches this cache."
                            rows={tokens}
                            rowKey={(token) => token.id}
                            columns={[
                                { heading: 'Name', cell: (token) => token.name },
                                { heading: 'Id', cell: (token) => code(token.id) },
                                { heading: 'Principal', cell: (token) => code(token.principal) },
                                { heading: 'Grants', cell: (token) => token.grants },
                                { heading: 'Expires', cell: (token) => expiry(token, now) },
                            ]}
                        />
                    )}
                </Gated>
            </Panel>
            <Panel id="users" title="Users">
                <Gated state={data.users} needs={NEEDS_TENANT_ADMIN}>
                    {(users) => (
                        <DataTable
                            caption="Users"
                            empty="No user is registered."
                            rows={users}
                            rowKey={(user) => `${user.issuer}\n${user.subject}`}
                            columns={[
                                { heading: 'Label', cell: (user) => user.label },
                                { heading: 'Issuer', cell: (user) => user.issuer },
                                { heading: 'Subject', cell: (user) => code(user.subject) },
                                { heading: 'Access here', cell: (user) => user.access ?? 'unknown' },
                                {
                                    heading: 'Status',
                                    cell: (user) =>
                                        user.disabled_at === null
                                            ? 'enabled'
                                            : `disabled ${formatInstant(user.disabled_at)}`,
                                },
                            ]}
                        />
                    )}
                </Gated>
            </Panel>
            <Panel id="grants" title="Grants">
                <Gated state={data.grants} needs={NEEDS_TENANT_ADMIN}>
                    {(grants) => (
                        <DataTable
                            caption="Grants"
                            empty="No principal holds a grant on this cache."
                            rows={grants}
                            rowKey={(grant) => `${grant.principal}\n${grant.covers}`}
                            columns={[
                                { heading: 'Principal', cell: (grant) => grant.principal },
                                { heading: 'Covers', cell: (grant) => grant.covers },
                                { heading: 'Scopes', cell: (grant) => grant.scopes },
                            ]}
                        />
                    )}
                </Gated>
            </Panel>
            <Panel id="issuers" title="OIDC issuers">
                <Gated state={data.issuers} needs={NEEDS_TENANT_ADMIN}>
                    {(issuers) => (
                        <DataTable
                            caption="OIDC issuers"
                            empty="No OIDC issuer is registered."
                            rows={issuers}
                            rowKey={(issuer) => issuer.issuer}
                            columns={[
                                { heading: 'Issuer', cell: (issuer) => code(issuer.issuer) },
                                { heading: 'Shape', cell: (issuer) => issuer.shape },
                                { heading: 'Registered', cell: (issuer) => formatInstant(issuer.created_at) },
                            ]}
                        />
                    )}
                </Gated>
            </Panel>
            <Panel id="policies" title="OIDC policies">
                <Gated state={data.policies} needs={NEEDS_TENANT_ADMIN}>
                    {(policies) => (
                        <DataTable
                            caption="OIDC policies"
                            empty="No workload policy reaches this cache."
                            rows={policies}
                            rowKey={(policy) => policy.name}
                            columns={[
                                { heading: 'Name', cell: (policy) => policy.name },
                                { heading: 'Issuer', cell: (policy) => code(policy.issuer) },
                                { heading: 'Matches claims', cell: (policy) => policy.claims },
                                { heading: 'Grants', cell: (policy) => policy.grants },
                            ]}
                        />
                    )}
                </Gated>
            </Panel>
        </>
    );
}
