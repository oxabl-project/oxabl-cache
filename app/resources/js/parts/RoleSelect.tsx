import { ROLE_LABELS, type Role } from './organization';

interface Props {
    id: string;
    label: string;
    roles: readonly Role[];
    value: Role;
    onChange: (role: Role) => void;
    disabled?: boolean;
}

/** A choice among the roles the viewer may give. */
export default function RoleSelect({ id, label, roles, value, onChange, disabled }: Props) {
    return (
        <div className="flex flex-col gap-1">
            <label htmlFor={id} className="notice">
                {label}
            </label>
            <select
                id={id}
                name="role"
                className="border-rule-strong bg-paper text-ink border px-3 py-2"
                value={value}
                disabled={disabled}
                onChange={(event) => {
                    const chosen = roles.find((role) => role === event.target.value);
                    if (chosen !== undefined) {
                        onChange(chosen);
                    }
                }}
            >
                {roles.map((role) => (
                    <option key={role} value={role}>
                        {ROLE_LABELS[role]}
                    </option>
                ))}
            </select>
        </div>
    );
}
