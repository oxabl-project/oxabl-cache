/** The wordmark is the single word `oxabl` in Michroma. The product name beside it is chrome. */
export default function Logo() {
    return (
        <span className="inline-flex items-baseline gap-3">
            <span className="font-wordmark text-code text-ink inline-block shrink-0 lowercase">oxabl</span>
            <span className="font-chrome text-chrome text-ink-muted uppercase">cache</span>
        </span>
    );
}
