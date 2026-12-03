import { router } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { useState } from 'react';
import { AccountNotices } from '../parts/AccountForm';
import { ROLE_LABELS, type Role } from '../parts/organization';

type Props =
    | { state: 'missing' | 'invalid' }
    | { state: 'wrong_account' | 'unverified'; email: string; account_email: string }
    | { state: 'already_member'; organization: { id: string; name: string } }
    | {
          state: 'ready';
          organization: { id: string; name: string };
          role: Role;
          inviter: string | null;
      };

/**
 * An invitation from a mailed link. Only the account with the invited, verified email sees which
 * organization it is for and accepts it.
 */
export default function Invitation(props: Props) {
    return (
        <div className="flex max-w-xl flex-col gap-6">
            <h1>Invitation</h1>
            <AccountNotices />
            <Body {...props} />
        </div>
    );
}

function Body(props: Props) {
    const [busy, setBusy] = useState(false);
    switch (props.state) {
        case 'missing':
            return (
                <p className="notice" data-state="missing">
                    No invitation link was opened here. Open the link from the invitation mail.
                </p>
            );
        case 'invalid':
            return (
                <p className="notice error" role="alert" data-state="invalid">
                    This invitation link no longer works: it was used, revoked, replaced by a newer one, or it expired.
                    Ask the person who invited you for a new one.
                </p>
            );
        case 'wrong_account':
            return (
                <p className="notice error" role="alert" data-state="wrong-account">
                    This invitation is for <span className="text-code">{props.email}</span>, and you are logged in as{' '}
                    <span className="text-code">{props.account_email}</span>. Log out, then log in or sign up with the
                    invited email.
                </p>
            );
        case 'unverified':
            return (
                <p className="notice error" role="alert" data-state="unverified">
                    This invitation is for <span className="text-code">{props.email}</span>. Verify that email first:
                    open the link of the verification mail, then open the invitation link again.
                </p>
            );
        case 'already_member':
            return (
                <p className="notice" data-state="already-member">
                    You are already a member of <a href={`/orgs/${props.organization.id}`}>{props.organization.name}</a>
                    .
                </p>
            );
        case 'ready': {
            const accept = (): void => {
                setBusy(true);
                router.post('/invitation', {}, { onFinish: () => setBusy(false) });
            };
            return (
                <section className="flex flex-col items-start gap-4" data-state="ready">
                    <p>
                        {props.inviter ?? 'Someone'} invites you to join <strong>{props.organization.name}</strong> as{' '}
                        {ROLE_LABELS[props.role].toLowerCase()}.
                    </p>
                    <Button data-variant="solid" disabled={busy} onClick={accept}>
                        Accept the invitation
                    </Button>
                </section>
            );
        }
    }
}
