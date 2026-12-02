/** The outcome of a step that can fail for a reason outside the program's control. */
export type Result<T, E> = { readonly ok: true; readonly value: T } | { readonly ok: false; readonly error: E };

export function ok<T>(value: T): Result<T, never> {
    return { ok: true, value };
}

export function err<E>(error: E): Result<never, E> {
    return { ok: false, error };
}

/** A sign-in step that failed, with words for the person who sees it. */
export interface SignInError {
    readonly message: string;
}

export function fail(message: string): Result<never, SignInError> {
    return err({ message });
}
