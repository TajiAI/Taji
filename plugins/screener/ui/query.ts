/** The first query: the kernel's `get/screener` refuses one with neither `list` nor `scan`, so the day's gainers. */
export const QUERY = "class=equity&list=percent_change_gainers";
export const readOf = (query: string) => `get/screener?${query}`;
export const READ = readOf(QUERY);
