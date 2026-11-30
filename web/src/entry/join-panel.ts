import { decodeJoinRequests } from "../lib/access.ts";
import type { App } from "../lib/app.ts";
import { approvePass, loadReview, type PassInput, type PassReport } from "../lib/approval.ts";
import type { ChosenRole } from "../lib/owner-messages.ts";
import { el } from "../lib/dom.ts";
import { showTitleBadge } from "../views/badge.ts";
import { approvalView } from "../views/approve.ts";
import { joinRequestsView } from "../views/join.ts";
import { NEEDS_CACHE_ADMIN, panel } from "../views/panel.ts";
import type { OwnerSession, OwnerState } from "./owner-state.ts";

interface Env {
  readonly app: App;
  readonly cacheId: string;
  readonly owner: OwnerState;
}

const NO_ISSUER =
  "This vault pins no sign-in issuer, so the dashboard cannot check a join request with it. Approve with the CLI, or make a vault for a repository that has a [login] table.";

function reportText(report: PassReport): string {
  const parts: string[] = [];
  if (report.rosterVersion !== null) {
    parts.push(
      `Added ${report.added.join(", ")} to the roster (version ${String(report.rosterVersion)}).`,
    );
  }
  if (report.rejected > 0) {
    parts.push(`Marked ${String(report.rejected)} rejected.`);
  }
  return [...parts, ...report.problems].join(" ");
}

async function renderLocked(env: Env): Promise<void> {
  const requests = await env.app.api.get(
    `/v1/caches/${env.cacheId}/join-requests`,
    decodeJoinRequests,
  );
  const view = panel("join-requests");
  if (requests.ok) {
    showTitleBadge("join-requests", requests.value.length);
    view.content(joinRequestsView(requests.value, env.app.nowSeconds()));
  } else {
    view.failure(requests.error, NEEDS_CACHE_ADMIN);
  }
}

function passInput(env: Env, session: OwnerSession, issuer: string): PassInput {
  return {
    api: env.app.api,
    worker: session.worker,
    cacheId: env.cacheId,
    issuer,
    nowSeconds: env.app.nowSeconds,
  };
}

async function runPass(
  env: Env,
  session: OwnerSession,
  chosen: readonly ChosenRole[],
  issuer: string,
): Promise<void> {
  const view = panel("join-requests");
  const input = passInput(env, session, issuer);
  const review = await loadReview(input);
  if (!review.ok || review.value.keys === null) {
    view.message("error", review.ok ? (review.value.problem ?? "") : review.error);
    return;
  }
  const done = await approvePass(input, { keys: review.value.keys, chosen }, session.vaultVersion);
  if (done.ok) {
    session.vaultVersion = done.value.vaultVersion;
    view.message(done.value.problems.length === 0 ? "ok" : "error", reportText(done.value));
  } else {
    view.message("error", done.error);
  }
}

async function renderUnlocked(
  env: Env,
  session: OwnerSession,
  redraw: () => Promise<void>,
): Promise<void> {
  const view = panel("join-requests");
  const { issuer } = session.summary;
  if (issuer === null) {
    view.content(
      el("p", { className: "notice", attributes: { "data-state": "no-issuer" } }, NO_ISSUER),
    );
    return;
  }
  const review = await loadReview(passInput(env, session, issuer));
  if (env.owner.current() !== session) {
    return;
  }
  if (!review.ok) {
    view.content(
      el(
        "p",
        { className: "notice error", attributes: { role: "alert", "data-state": "refused" } },
        review.error,
      ),
    );
    return;
  }
  showTitleBadge("join-requests", review.value.requests.length);
  const list = approvalView(review.value.requests, env.app.nowSeconds(), {
    add: (chosen, button) => {
      button.disabled = true;
      void runPass(env, session, chosen, issuer).then(redraw);
    },
  });
  const problem = review.value.problem;
  view.content(
    problem === null
      ? list
      : el(
          "div",
          {},
          el(
            "p",
            { className: "notice error", attributes: { role: "alert" } },
            `The sign-ins could not be checked: ${problem}`,
          ),
          list,
        ),
  );
}

/**
 * Lists the pending join requests of a cache and puts their count in the panel title. With the
 * owner key unlocked it also checks each request and adds the chosen ones to the roster.
 */
export async function loadJoinPanel(app: App, cacheId: string, owner: OwnerState): Promise<void> {
  const env: Env = { app, cacheId, owner };
  const redraw = async (): Promise<void> => {
    const session = owner.current();
    if (session === null) {
      await renderLocked(env);
    } else {
      await renderUnlocked(env, session, redraw);
    }
  };
  owner.onChange(() => {
    panel("join-requests").clearMessage();
    void redraw();
  });
  await redraw();
}
