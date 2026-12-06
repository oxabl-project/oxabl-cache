import { DatabaseSync } from 'node:sqlite';
import type { RunningApp } from './app';

/** Writes `count` more rows into an organization's audit log, each with a target `<label>-<n>@example.test`. */
export function fillAuditLog(app: RunningApp, organization: string, count: number, label: string): void {
    const database = new DatabaseSync(app.database);
    try {
        database.exec('PRAGMA busy_timeout = 5000');
        const found = database.prepare('SELECT id FROM organizations WHERE public_id = ?').get(organization) as
            | { id: number }
            | undefined;
        if (found === undefined) {
            throw new Error(`no organization ${organization}`);
        }
        const insert = database.prepare(
            `INSERT INTO audit_log (organization_id, action, target, details, created_at)
             VALUES (?, 'invitation.sent', ?, '{}', strftime('%Y-%m-%d %H:%M:%f', 'now'))`,
        );
        database.exec('BEGIN');
        for (let n = 0; n < count; n += 1) {
            insert.run(found.id, `${label}-${String(n).padStart(3, '0')}@example.test`);
        }
        database.exec('COMMIT');
    } finally {
        database.close();
    }
}

/** Writes `count` console actions on a tenant, each with the reason `<label>-<n>`. */
export function fillConsoleAudit(app: RunningApp, tenant: string, count: number, label: string): void {
    const database = new DatabaseSync(app.database);
    try {
        database.exec('PRAGMA busy_timeout = 5000');
        const insert = database.prepare(
            `INSERT INTO console_audit (actor, action, tenant_id, before, after, reason, created_at)
             VALUES ('console', 'tenant.suspended', ?, '{}', '{}', ?, strftime('%Y-%m-%d %H:%M:%f', 'now'))`,
        );
        database.exec('BEGIN');
        for (let n = 0; n < count; n += 1) {
            insert.run(tenant, `${label}-${String(n).padStart(3, '0')}`);
        }
        database.exec('COMMIT');
    } finally {
        database.close();
    }
}
