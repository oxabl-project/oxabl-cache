import { SegmentedControl, SegmentedControlItem } from '@ui-sdk/react/segmented-control';
import { chooseThemeMode, themeModeOf, useThemeMode } from '../chrome/theme';

// Three states rather than two: a binary switch cannot express "follow the system", so once it
// were touched the reader could never hand the choice back.
const MODES = [
    { value: 'system', label: 'Auto' },
    { value: 'light', label: 'Light' },
    { value: 'dark', label: 'Dark' },
] as const;

export default function ThemeControl() {
    const mode = useThemeMode();

    return (
        <SegmentedControl
            data-theme-control
            aria-label="Colour theme"
            value={mode}
            onValueChange={(next) => {
                const chosen = themeModeOf(next);
                if (chosen !== null) {
                    chooseThemeMode(chosen);
                }
            }}
        >
            {MODES.map(({ value, label }) => (
                <SegmentedControlItem key={value} value={value}>
                    {label}
                </SegmentedControlItem>
            ))}
        </SegmentedControl>
    );
}
