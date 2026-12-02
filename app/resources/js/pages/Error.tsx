interface Props {
    error: {
        status: number;
        message: string;
    };
}

export default function Error({ error }: Props) {
    return (
        <div className="text-ink-muted flex items-center gap-4">
            <span className="border-rule text-ink border-r pr-4 text-[1.0625rem] font-medium">{error.status}</span>
            <p className="text-code">{error.message}</p>
        </div>
    );
}
