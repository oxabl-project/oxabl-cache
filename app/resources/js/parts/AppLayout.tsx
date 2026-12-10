import { usePage } from '@inertiajs/react';
import { useEffect, type ReactNode } from 'react';
import { followSystemTheme } from '../chrome/theme';
import HeldWriteNotice from './HeldWrite';
import Navbar from './Navbar';
import { usePlace } from './organization';

/**
 * The frame every page wears: the skip link, the bar and the main landmark. A member who holds a
 * cache session sees the member's links, and an account of the hosted service its page.
 */
export default function AppLayout({ children }: { children: ReactNode }) {
    const { props } = usePage();
    const signedIn = props['signed_in'] === true;
    const account = props['logged_in'] === true;
    const { base } = usePlace();

    useEffect(followSystemTheme, []);

    return (
        <>
            <a className="skip" href="#main">
                Skip to the content
            </a>
            <Navbar signedIn={signedIn} account={account} base={base} />
            <main id="main" className="mx-auto w-full max-w-7xl px-4 py-12 sm:px-6">
                <HeldWriteNotice />
                {children}
            </main>
        </>
    );
}
