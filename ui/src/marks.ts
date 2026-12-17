// Every compiled-in plugin's mark, `plugins/<id>/ui/mark.{svg,png}`, by its directory name: the wire key of its Connections row.
const files = import.meta.glob<string>("../../plugins/*/ui/mark.{svg,png}", { eager: true, query: "?url", import: "default" });

/** A mark and its height in px (`setBrokerageMarks`'s table). */
export const MARKS: Record<string, { src: string; height: number }> = Object.fromEntries(Object.entries(files).map(([path, src]) => [path.split("/").at(-3)!, { src, height: 20 }]));
