/** What the harness needs of a provider it started in Docker. */
export interface Idp {
    /** The test authority's certificate, which the provider's TLS certificate chains to. */
    readonly ca: Buffer;
    /** Removes the provider's containers. */
    readonly stop: () => void;
}

/** How to start one provider and name the sign-in of the tenant that uses it. */
export interface IdpSetup<I extends Idp> {
    /** The name the provider answers to; the browser world's certificate and DNS name it. */
    readonly host: string;
    readonly issuer: string;
    /** The client id the tenant's sign-in names, once the provider is configured. */
    readonly clientId: (idp: I) => string;
    /** Starts the provider behind TLS from the certificate files, published on port 443 of the loopback address. */
    readonly start: (certificateFile: string, keyFile: string, ca: Buffer) => Promise<I>;
}
