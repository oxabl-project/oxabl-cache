import { signOut, startApp } from "../lib/app.ts";
import { requireButton } from "../lib/dom.ts";
import { loadIssuerPanel, loadPolicyPanel } from "./sign-in-panels.ts";

async function main(): Promise<void> {
  const app = startApp();
  if (app === null) {
    return;
  }
  requireButton("sign-out").addEventListener("click", () => {
    void signOut(app);
  });
  const reload = async (): Promise<void> => {
    await Promise.all([loadIssuerPanel(app, reload), loadPolicyPanel(app, reload)]);
  };
  await reload();
}

await main();
