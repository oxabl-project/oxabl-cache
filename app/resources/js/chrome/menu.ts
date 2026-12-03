import { useEffect, useState } from 'react';

/** Tailwind's `sm` breakpoint, written once here and once as `sm:` in the markup. */
const DESKTOP_QUERY = '(min-width: 40rem)';

/**
 * The open state of the menu panel. The panel exists below 640px, so it closes at once when the
 * viewport grows past it, and when a back-forward cache restore brings the page back wider.
 */
export function useMenuPanel(): readonly [boolean, (open: boolean) => void] {
    const [open, setOpen] = useState(false);

    useEffect(() => {
        const desktop = window.matchMedia(DESKTOP_QUERY);
        const closeIfDesktop = (): void => {
            if (desktop.matches) {
                setOpen(false);
            }
        };
        const onPageShow = (event: PageTransitionEvent): void => {
            if (event.persisted) {
                closeIfDesktop();
            }
        };
        desktop.addEventListener('change', closeIfDesktop);
        window.addEventListener('pageshow', onPageShow);
        closeIfDesktop();
        return () => {
            desktop.removeEventListener('change', closeIfDesktop);
            window.removeEventListener('pageshow', onPageShow);
        };
    }, []);

    return [open, setOpen];
}
