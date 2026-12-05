# Billing live check

`billing.spec.ts` runs the app's billing against the real Stripe API in a sandbox: the real cache server, the app in hosted mode with no `STRIPE_API_BASE`, `BILLING_PLANS` built from sandbox prices, and `stripe listen` forwarding the sandbox's events to `POST /hooks/stripe`. It is not part of CI. Each test records what it found in `test-results/stripe-live.log`, or in `$STRIPE_LIVE_RESULTS`, with every Stripe object it created and deleted.

Run it from `app/`, inside `nix develop`, with `pnpm run build`, `cargo build --bins` and the workspace's `cargo build -p oxabl-cache-server` done:

```sh
STRIPE_TEST_KEY=rk_test_… bash tests/stripe-live/run.sh
```

- Without `STRIPE_TEST_KEY` the run is skipped (exit 0). A key that does not start with `rk_test_` or `sk_test_` stops it (exit 2): the harness never runs against a live account. A restricted key needs write access to products, prices, customers, payment methods, subscriptions, invoices, Checkout sessions, the customer portal (sessions and configurations), test clocks, and read access to events. The key reaches the app and the Stripe CLI through their environment, never their arguments, and no file or log line carries it.
- The Stripe CLI is `$STRIPE_CLI`, else `stripe` on `PATH`, else `nix build nixpkgs#stripe-cli`. It runs with a home directory of the run's own, so it writes no configuration into yours.
- It needs the internet (Stripe's API and its Checkout and portal pages). The browser is the dev shell's Chromium.
- `STRIPE_LIVE_DIR` names a directory for the run's files (the default is the system temporary directory).

**What it leaves in the sandbox.** Two products, `oxabl-cache live check Small` and `… Large`, each with one monthly price, found by their metadata (`oxabl_cache_live_check=true`, `plan`) and created only when missing. The default customer portal configuration with plan changes turned on for the two products (Stripe makes the default configuration with the first portal session; the portal's `subscription_update_confirm` flow needs plan changes on). Everything else it creates is named with the prefix `oxabl-cache live check`, has the metadata `oxabl_cache_live_check=true`, and is cancelled or deleted at the end: the Checkout customer (its subscription is cancelled by the deletion test, or by the clean-up), any open Checkout session of it, and the test clocks with their customers.

| Test | Shows |
| --- | --- |
| Checkout | An owner chooses a plan; the app makes the customer and a Checkout session; the browser pays on `checkout.stripe.com` with `4242 4242 4242 4242`; the real events reach the hook; the billing page shows the plan, the organization has the subscription's item and paid period, and the server's tenant has the plan's `hard_bytes` |
| Portal | The plan change: the app's `subscription_update_confirm` session is accepted by Stripe, the browser confirms on `billing.stripe.com`, and the events set the new plan and quota |
| Deletion | The owner deletes the Checkout organization: the app cancels its subscription with Stripe (`DELETE /v1/subscriptions/{id}`) before it suspends the tenant, and `customer.subscription.deleted` reaches the hook |
| Grace | On a test clock: a renewal with `pm_card_chargeCustomerFail` fails, `invoice.payment_failed` starts 7 days of grace and mails the notice; `billing:enforce` an hour before the grace's end leaves the tenant active, an hour after suspends it; paying the invoice with `pm_card_visa` ends the grace and resumes the tenant |
| Cancel | On a test clock: a subscription with `cancel_at_period_end` ends at the period's end; `customer.subscription.deleted` keeps the paid period; `billing:enforce` after it suspends the tenant, puts it back on the default plan's quota, and the organization lapses with `delete_after` 31 days after the paid period |
| Events | Every event of the run's customers reached the hook and got a 200, carries the API version the app pins and `livemode: false`; the shape of each type the app reads is recorded; neither the key nor the webhook secret is in the app's log |

`console.spec.ts` checks the operator console's Stripe panel against the same sandbox: the hosted app with `OPERATOR_CONSOLE=true`, an account made an operator with `operator:grant`, and the page `/console/health`. It needs no `stripe listen`. It records every finding the panel shows (name, state, message), the facts and the endpoints table in `test-results/stripe-live-console.log`, or in `$STRIPE_LIVE_CONSOLE_RESULTS`. It asserts only what holds for any sandbox: the page renders, each finding has a state (`ok`, `problem` or `unknown`), a finding that comes from a 403 names the permission the key lacks, and neither the key nor a webhook secret is in any response body or the app's log. A restricted key also needs read access to webhook endpoints and to the customer portal configuration for the panel to say more than `unknown`. The spec makes the same two products as the billing spec when they are missing, and nothing else.

Two shortcuts, both by hand in the app's database, are named in the code:

- The wizard needs an identity provider, so the harness makes each organization's tenant with the operator token, under the organization's id as the wizard names it, and links it (`organizations.tenant_id`). The browser suite covers the wizard.
- Checkout cannot put a customer on a test clock, so the grace and cancel tests make the customer through the API on a clock and link it (`organizations.stripe_customer_id`).

A test clock moves Stripe's time only, and only for the objects on it: the periods and invoices follow the clock, but each event's `created` is the real time. The app's time moves with libfaketime for `billing:enforce` alone, set from the times the app stored (the grace's end, the paid period's end).
