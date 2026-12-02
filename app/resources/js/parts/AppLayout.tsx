import { usePage } from '@inertiajs/react';
import { useEffect, type ReactNode } from 'react';
import { followSystemTheme } from '../chrome/theme';
import Navbar from './Navbar';

/**
 * The frame every page wears: the skip link, the bar and the main landmark. A page that carries
 * the signed-in member under `me` shows the member's links.
 */
export default function AppLayout({ children }: { children: ReactNode }) {
    const { props } = usePage();
    const signedIn = props['me'] !== undefined && props['me'] !== null;

    useEffect(followSystemTheme, []);

    return (
        <>
            <a className="skip" href="#main">
                Skip to the content
            </a>
            <Navbar signedIn={signedIn} />
            <main id="main" className="mx-auto w-full max-w-7xl px-4 py-12 sm:px-6">
                {children}
            </main>
        </>
    );
}
