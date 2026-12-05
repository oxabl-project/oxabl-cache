import { Link, usePage } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import { Field, FieldDescription, FieldError, FieldLabel } from '@ui-sdk/react/field';
import { Input } from '@ui-sdk/react/input';

/** A provider the service offers, as the server lists it. */
export interface ProviderChoice {
    id: string;
    label: string;
}

interface TextFieldProps {
    name: string;
    label: string;
    type?: 'text' | 'email' | 'password';
    autoComplete: string;
    error?: string | undefined;
    description?: string;
    defaultValue?: string;
    required?: boolean;
    maxLength?: number;
}

/** One labelled input of an account form, with the server's message for it. */
export function TextField({
    name,
    label,
    type = 'text',
    autoComplete,
    error,
    description,
    defaultValue,
    required = true,
    maxLength = 255,
}: TextFieldProps) {
    return (
        <Field name={name} invalid={error === undefined ? undefined : true} className="flex w-full flex-col gap-1">
            <FieldLabel>{label}</FieldLabel>
            <Input
                name={name}
                type={type}
                autoComplete={autoComplete}
                defaultValue={defaultValue}
                spellCheck={false}
                maxLength={maxLength}
                required={required}
            />
            {description !== undefined && (
                <FieldDescription className="notice text-code">{description}</FieldDescription>
            )}
            {error === undefined ? (
                <FieldError className="notice error" />
            ) : (
                <FieldError className="notice error" match>
                    {error}
                </FieldError>
            )}
        </Field>
    );
}

export function SubmitButton({ busy, children }: { busy: boolean; children: string }) {
    return (
        <Button type="submit" data-variant="solid" disabled={busy}>
            {children}
        </Button>
    );
}

/**
 * The provider buttons. Each one leaves the app for the provider, so it is a plain link: the
 * server keeps the start of the sign-in in the session and sends the browser on.
 */
export function ProviderLinks({ providers, verb }: { providers: readonly ProviderChoice[]; verb: string }) {
    if (providers.length === 0) {
        return null;
    }

    return (
        <div className="flex flex-wrap gap-3" data-state="providers">
            {providers.map((provider) => (
                <Button key={provider.id} render={<a href={`/auth/${provider.id}/redirect`} />}>
                    {`${verb} with ${provider.label}`}
                </Button>
            ))}
        </div>
    );
}

interface Notice {
    kind: 'ok' | 'error';
    message: string;
}

function noticeOf(value: unknown): Notice | null {
    if (typeof value !== 'object' || value === null) {
        return null;
    }
    const { kind, message } = value as Record<string, unknown>;
    return (kind === 'ok' || kind === 'error') && typeof message === 'string' ? { kind, message } : null;
}

/**
 * What the last action said: an error notice it flashed, or the status line. The status line keeps
 * its height when it is empty, so a message does not push the form down.
 */
export function AccountNotices() {
    const page = usePage();
    const notice = noticeOf(page.flash['notice']);
    const status = typeof page.props['status'] === 'string' ? page.props['status'] : null;

    return (
        <>
            {notice?.kind === 'error' && (
                <p className="notice error" role="alert">
                    {notice.message}
                </p>
            )}
            <p className="notice min-h-[1.75rem]" role="status">
                {status ?? (notice?.kind === 'ok' ? notice.message : '')}
            </p>
        </>
    );
}

/** The line under the member's cache sign-in confusion: an account is not a cache sign-in. */
export function NotTheCacheSignIn() {
    return (
        <p className="notice">
            This is your account of the hosted service. To use a cache, open your <Link href="/orgs">organization</Link>{' '}
            and sign in there with its identity provider.
        </p>
    );
}
