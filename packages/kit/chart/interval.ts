// Words for a timeframe.

/** The interval word: a bare unit counts one ("D" reads "1D"). */
export const intervalWord = (timeframe: string) => (/^[DWM]$/.test(timeframe) ? `1${timeframe}` : timeframe);

/** The event the page sends the toolbar's interval for a bare digit or comma typed (`packages/kit/shell/keys.ts`): its box opens with `detail`. */
export const DIGIT = "taji:digit";
