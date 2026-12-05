/** What a screen reader hears when a column head's click sorts (`null` direction: the sort is cleared). */
export const sortLine = (head: string, dir: "ascending" | "descending" | null) => (dir ? `Sorted by ${head}, ${dir}` : "Unsorted");
