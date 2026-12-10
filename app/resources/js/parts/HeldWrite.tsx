import { router, usePage } from '@inertiajs/react';
import { useEffect } from 'react';
import { sameOriginPath } from './held-write-url';

/**
 * A write the server held while the person confirmed who they are, handed to its page once after
 * the confirmation (`take_held_write` in `src/hosted/accounts/recent.rs`). Without a secret the page
 * sends it again; with one, its form comes back filled in with the other fields and the secrets are
 * typed again.
 */
type Method = 'post' | 'put' | 'patch' | 'delete';
type Payload = NonNullable<Parameters<typeof router.visit>[1]>['data'];

export interface HeldWrite {
    id: string;
    method: Method;
    url: string;
    data: Record<string, unknown>;
    /** The secret fields, which the server never kept. */
    retype: string[];
}

const METHODS: readonly string[] = ['post', 'put', 'patch', 'delete'] satisfies Method[];
/** The writes already sent again or filled in, so a second render does not repeat one. */
const handled = new Set<string>();

function heldWriteOf(value: unknown): HeldWrite | null {
    if (typeof value !== 'object' || value === null) {
        return null;
    }
    const { id, method, url: given, data, retype } = value as Record<string, unknown>;
    const url = typeof given === 'string' ? sameOriginPath(given, location.origin) : null;
    if (
        typeof id !== 'string' ||
        typeof method !== 'string' ||
        !METHODS.includes(method) ||
        url === null ||
        typeof data !== 'object' ||
        data === null ||
        !Array.isArray(retype) ||
        !retype.every((name) => typeof name === 'string')
    ) {
        return null;
    }
    return { id, method: method as Method, url, data: data as Record<string, unknown>, retype: retype as string[] };
}

/** The held write this page view was handed, if any. */
export function useHeldWrite(): HeldWrite | null {
    return heldWriteOf(usePage().props['held_write']);
}

/** The fields a held write kept, for a page whose form keeps its fields in React state. */
export function useKeptFields(url: string): Record<string, unknown> | null {
    const held = useHeldWrite();
    return held !== null && held.url === url ? held.data : null;
}

function formFor(url: string): HTMLFormElement | null {
    for (const form of Array.from(document.forms)) {
        const action = form.getAttribute('action');
        if (action !== null && new URL(action, location.origin).href === new URL(url, location.origin).href) {
            return form;
        }
    }
    return null;
}

function fill(form: HTMLFormElement, held: HeldWrite): void {
    for (const [name, value] of Object.entries(held.data)) {
        const field = form.elements.namedItem(name);
        if (field instanceof HTMLInputElement && (field.type === 'checkbox' || field.type === 'radio')) {
            field.checked = value === true || value === field.value;
        } else if (
            (field instanceof HTMLInputElement ||
                field instanceof HTMLTextAreaElement ||
                field instanceof HTMLSelectElement) &&
            (typeof value === 'string' || typeof value === 'number')
        ) {
            field.value = String(value);
        }
    }
    const first = held.retype
        .map((name) => form.elements.namedItem(name))
        .find((field) => field instanceof HTMLElement);
    if (first instanceof HTMLElement) {
        first.focus();
    }
}

/** Sends the held write again, or fills its form; and says what is left to do. */
export default function HeldWriteNotice() {
    const held = useHeldWrite();

    useEffect(() => {
        if (held === null || handled.has(held.id)) {
            return;
        }
        handled.add(held.id);
        if (held.retype.length === 0) {
            // The history entry of this page must not hold the write: Back into it would send it again.
            router.replaceProp('held_write', null);
            // After the visit that brought this page has finished.
            window.setTimeout(() => {
                router.visit(held.url, {
                    method: held.method,
                    data: held.data as Payload,
                    preserveScroll: true,
                });
            }, 0);
            return;
        }
        const form = formFor(held.url);
        if (form !== null) {
            fill(form, held);
        }
    }, [held]);

    if (held === null || held.retype.length === 0) {
        return null;
    }
    return (
        <p className="notice mb-6" role="status" data-state="held-write-retype">
            You confirmed it is you. The other fields are as you left them: type the secret fields again (
            {held.retype.join(', ')}), then send the form.
        </p>
    );
}
