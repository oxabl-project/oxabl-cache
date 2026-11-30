import { type Api, createApi } from "./api.ts";
import { SESSION_TIMER_MS_MAX } from "./limits.ts";
import { dropSession, loadSession, rememberedTenant, type Session } from "./session.ts";

/** The signed-in page's view of the world; passed down, never reached through a global. */
export interface App {
  readonly api: Api;
  readonly session: Session;
  readonly storage: Storage;
  readonly origin: string;
  readonly nowSeconds: () => number;
}

const base = import.meta.env.BASE_URL;

export const paths = {
  home: base,
  callback: `${base}callback/`,
  caches: `${base}caches/`,
  signIn: `${base}sign-in/`,
  cache: (id: string): string => `${base}cache/?id=${encodeURIComponent(id)}`,
} as const;

export function nowSeconds(): number {
  return Math.floor(Date.now() / 1000);
}

function signInAddress(storage: Storage, reason: string | null): string {
  const query = new URLSearchParams();
  const tenant = rememberedTenant(storage);
  if (tenant !== null) {
    query.set("tenant", tenant);
  }
  if (reason !== null) {
    query.set("reason", reason);
  }
  const text = query.toString();
  return text === "" ? paths.home : `${paths.home}?${text}`;
}

/** Drops the session and shows the sign-in page. */
export function returnToSignIn(storage: Storage, reason: string | null): void {
  const address = signInAddress(storage, reason);
  dropSession(storage);
  window.location.replace(address);
}

/**
 * Starts a page that needs a session. Without a valid one it goes to sign-in and returns `null`.
 * A 401 on any call, or the session's own expiry, does the same.
 */
export function startApp(): App | null {
  const storage = window.sessionStorage;
  const session = loadSession(storage, nowSeconds());
  if (session === null) {
    returnToSignIn(storage, "signin");
    return null;
  }
  const api = createApi({
    origin: window.location.origin,
    token: session.token,
    onUnauthenticated: () => {
      returnToSignIn(storage, "expired");
    },
  });
  const remainingMs = Math.min(
    (session.expiresAtSeconds - nowSeconds()) * 1000,
    SESSION_TIMER_MS_MAX,
  );
  window.setTimeout(() => {
    returnToSignIn(storage, "expired");
  }, remainingMs);
  return { api, session, storage, origin: window.location.origin, nowSeconds };
}

/** Revokes the session on the server, then drops it here whatever the server said. */
export async function signOut(app: App): Promise<void> {
  const quietApi = createApi({ origin: app.origin, token: app.session.token });
  await quietApi.deleteSession();
  returnToSignIn(app.storage, "signedout");
}
