/** Stops the unit of work when a programmer error is found. Operating errors use `Result`. */
export function assert(condition: boolean, message: string): asserts condition {
  if (!condition) {
    throw new Error(`assertion failed: ${message}`);
  }
}
