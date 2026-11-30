import type { App } from "../lib/app.ts";
import { loadJoinPanel } from "./join-panel.ts";
import { loadOwnerPanel } from "./owner-panel.ts";
import { createOwnerState } from "./owner-state.ts";

/** The owner key panel and the join requests panel, which share one lock state. */
export async function loadOwnerPanels(app: App, cacheId: string): Promise<void> {
  const owner = createOwnerState();
  await Promise.all([loadOwnerPanel({ app, cacheId, owner }), loadJoinPanel(app, cacheId, owner)]);
}
