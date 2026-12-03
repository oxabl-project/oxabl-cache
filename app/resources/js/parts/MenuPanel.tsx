import { Link } from '@inertiajs/react';
import { Dialog, DialogBackdrop, DialogClose, DialogContent, DialogTitle, DialogTrigger } from '@ui-sdk/react/dialog';
import { useMenuPanel } from '../chrome/menu';
import ThemeControl from './ThemeControl';
import { signOut, type NavLink } from './nav';

interface Props {
    className?: string;
    links: readonly NavLink[];
    signedIn: boolean;
    base: string;
}

// The panel is never hidden by a media query: `display: none` on an open dialog does not close it,
// and the reader would be trapped by an invisible panel. The width backstop is `useMenuPanel`.
export default function MenuPanel({ className, links, signedIn, base }: Props) {
    const [open, setOpen] = useMenuPanel();

    return (
        <Dialog open={open} onOpenChange={setOpen}>
            <DialogTrigger data-menu-control aria-label="Open menu" className={className}>
                <span className="block h-px w-[20px] bg-current" />
                <span className="block h-px w-[20px] bg-current" />
                <span className="block h-px w-[20px] bg-current" />
            </DialogTrigger>
            <DialogBackdrop />
            <DialogContent data-menu-panel>
                <DialogTitle className="sr-only">Site menu</DialogTitle>
                <div className="mx-auto w-full max-w-7xl px-4 pt-3 pb-[max(24px,env(safe-area-inset-bottom))]">
                    <div className="flex min-h-[72px] items-center justify-end">
                        <DialogClose data-menu-close>close</DialogClose>
                    </div>
                    <div className="border-rule border-t">
                        {links.map(({ href, label }) => (
                            <DialogClose key={href} data-menu-row render={<Link href={href} />}>
                                {label}
                            </DialogClose>
                        ))}
                        {signedIn && (
                            <DialogClose data-menu-row onClick={() => signOut(base)}>
                                sign out
                            </DialogClose>
                        )}
                    </div>
                    <div className="flex pt-6">
                        <ThemeControl />
                    </div>
                </div>
            </DialogContent>
        </Dialog>
    );
}
