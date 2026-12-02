// The part of the Trusted Types API the page uses; TypeScript's DOM library does not ship it.
interface TrustedScriptURL {
    toString(): string;
}

interface TrustedTypePolicy {
    createScriptURL(input: string): TrustedScriptURL;
}

interface TrustedTypePolicyFactory {
    createPolicy(name: string, rules: { createScriptURL: (input: string) => string }): TrustedTypePolicy;
}

declare const trustedTypes: TrustedTypePolicyFactory | undefined;
