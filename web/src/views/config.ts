import { renderCacheToml } from "../lib/cache-toml.ts";
import { el } from "../lib/dom.ts";
import type { CacheInfo, LoginConfig, Me } from "../lib/protocol.ts";
import { copyButton } from "./copy.ts";

export interface CacheTomlSource {
  readonly server: string;
  readonly me: Me;
  readonly info: CacheInfo;
  readonly ownerKeysHex: readonly string[];
  readonly login: LoginConfig | null;
}

/** The ready-to-commit `.oxabl/cache.toml` with its copy button. */
export function cacheTomlView(source: CacheTomlSource): HTMLElement {
  const { server, me, info, ownerKeysHex, login } = source;
  if (ownerKeysHex.length === 0) {
    return el(
      "p",
      { className: "notice" },
      "No owner key is registered, so there is no file to commit yet.",
    );
  }
  const toml = renderCacheToml({
    server,
    tenant: me.tenant,
    cache: info.id,
    ownerKeysHex,
    rosterVersion: info.rosterVersion,
    login: login === null ? null : { issuer: login.issuer, clientId: login.clientId },
  });
  const note =
    info.rosterVersion === 0
      ? el(
          "p",
          { className: "notice" },
          "This cache has no roster yet. Publish the first roster before you commit the file.",
        )
      : el(
          "p",
          {},
          "Commit this file as ",
          el("code", {}, ".oxabl/cache.toml"),
          " at the repository root. It holds no secret.",
        );
  const code = el(
    "pre",
    { attributes: { tabindex: "0", "data-testid": "cache-toml" } },
    el("code", {}, toml),
  );
  return el("div", {}, note, code, copyButton("Copy cache.toml", toml));
}
