/**
 * Chrome's words when the page's Permissions-Policy denies Web Bluetooth and this build has none
 * (Chrome and Electron on Linux): allowed then, and only then. `known` is the browser's own
 * `document.featurePolicy.features()`.
 */
export const NO_BLUETOOTH = "Error with Permissions-Policy header: Unrecognized feature: 'bluetooth'.";
export const policyNoise = (text: string, known: readonly string[]) => text === NO_BLUETOOTH && !known.includes("bluetooth");
