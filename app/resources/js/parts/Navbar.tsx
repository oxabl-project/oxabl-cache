import { Link } from '@inertiajs/react';
import { Button } from '@ui-sdk/react/button';
import Logo from './Logo';
import MenuPanel from './MenuPanel';
import ThemeControl from './ThemeControl';
import { navLinks, signOut } from './nav';

interface Props {
    signedIn: boolean;
    account: boolean;
    /** Where the member's pages are: empty self-hosted, `/orgs/{id}` in an organization. */
    base: string;
}

// `hidden sm:flex` on the links-and-theme wrapper is the `display: flex` the bar has from 640px up.
// Below it those two things move into the menu panel: the theme control is the widest object on the
// bar and the reason the wordmark and the links no longer fit beside it. `sm:hidden` on the menu
// control and the media query in `chrome/menu.ts` are the same breakpoint and change together.
export default function Navbar({ signedIn, account, base }: Props) {
    const links = navLinks(signedIn, account, base);

    return (
        <nav className="border-rule bg-paper border-b" aria-label="Primary navigation">
            <div className="mx-auto flex min-h-[72px] w-full max-w-7xl flex-wrap items-center justify-between gap-3 px-4 py-3 sm:px-6">
                <Link href="/" aria-label="oxabl cache home">
                    <Logo />
                </Link>

                <div className="hidden flex-wrap items-center justify-end gap-x-4 gap-y-3 sm:flex">
                    {links.length > 0 && (
                        <div className="font-chrome text-chrome flex items-center gap-2 uppercase md:gap-4">
                            {links.map(({ href, label }) => (
                                <Link key={href} className="text-ink-muted hover:text-ink" href={href}>
                                    {label}
                                </Link>
                            ))}
                            {signedIn && (
                                <>
                                    <span className="text-rule-strong" aria-hidden="true">
                                        ·
                                    </span>
                                    <Button data-bare onClick={() => signOut(base)}>
                                        sign out
                                    </Button>
                                </>
                            )}
                        </div>
                    )}
                    <ThemeControl />
                </div>

                <MenuPanel className="sm:hidden" links={links} signedIn={signedIn} base={base} />
            </div>
        </nav>
    );
}
