import type { App } from "../lib/app.ts";
import type { CacheInfo, Me } from "../lib/protocol.ts";
import { rememberedTenant } from "../lib/session.ts";
import { fetchLoginConfig } from "../lib/signin.ts";
import {
  decodeIssuers,
  decodeOwnerKeys,
  decodePolicies,
  decodePrincipalGrants,
  decodeTokens,
  decodeUsers,
} from "../lib/tenant.ts";
import {
  grantsTable,
  issuersTable,
  ownerKeysList,
  policiesTable,
  tokensTable,
  usersTable,
} from "../views/admin.ts";
import { cacheTomlView } from "../views/config.ts";
import { NEEDS_TENANT_ADMIN, panel } from "../views/panel.ts";

export async function loadAdminPanels(app: App, cacheId: string): Promise<void> {
  const [users, grants, tokens, issuers, policies] = await Promise.all([
    app.api.get("/v1/tenant/users", decodeUsers),
    app.api.get("/v1/tenant/grants", decodePrincipalGrants),
    app.api.get("/v1/tenant/tokens", decodeTokens),
    app.api.get("/v1/tenant/oidc/issuers", decodeIssuers),
    app.api.get("/v1/tenant/oidc/policies", decodePolicies),
  ]);
  const usersPanel = panel("users");
  const grantsPanel = panel("grants");
  const tokensPanel = panel("tokens");
  const issuersPanel = panel("issuers");
  const policiesPanel = panel("policies");
  if (users.ok) {
    usersPanel.content(usersTable(users.value, grants.ok ? grants.value : [], cacheId));
  } else {
    usersPanel.failure(users.error, NEEDS_TENANT_ADMIN);
  }
  if (grants.ok) {
    grantsPanel.content(grantsTable(grants.value, users.ok ? users.value : null, cacheId));
  } else {
    grantsPanel.failure(grants.error, NEEDS_TENANT_ADMIN);
  }
  if (tokens.ok) {
    tokensPanel.content(tokensTable(tokens.value, cacheId, app.nowSeconds()));
  } else {
    tokensPanel.failure(tokens.error, NEEDS_TENANT_ADMIN);
  }
  if (issuers.ok) {
    issuersPanel.content(issuersTable(issuers.value));
  } else {
    issuersPanel.failure(issuers.error, NEEDS_TENANT_ADMIN);
  }
  if (policies.ok) {
    policiesPanel.content(policiesTable(policies.value, cacheId));
  } else {
    policiesPanel.failure(policies.error, NEEDS_TENANT_ADMIN);
  }
}

export async function loadKeyPanels(app: App, me: Me, info: CacheInfo): Promise<void> {
  const [keys, login] = await Promise.all([
    app.api.get(`/v1/tenant/caches/${info.id}/owner-keys`, decodeOwnerKeys),
    fetchLoginConfig(app.origin, rememberedTenant(app.storage)),
  ]);
  const keysPanel = panel("owner-keys");
  const configPanel = panel("config");
  if (keys.ok) {
    keysPanel.content(ownerKeysList(keys.value));
    configPanel.content(
      cacheTomlView({
        server: app.origin,
        me,
        info,
        ownerKeysHex: keys.value,
        login: login.ok ? login.value : null,
      }),
    );
  } else {
    keysPanel.failure(keys.error, NEEDS_TENANT_ADMIN);
    configPanel.failure(
      keys.error,
      `${NEEDS_TENANT_ADMIN} The file pins the owner keys, which only a tenant admin can read.`,
    );
  }
}
