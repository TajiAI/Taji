import { clsx, type ClassValue } from "clsx";
import { extendTailwindMerge } from "tailwind-merge";

// The kit's classes carry Tailwind's `tw:` prefix (kit.css), which the merge must know to resolve conflicts.
const twMerge = extendTailwindMerge({ prefix: "tw" });

export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs));
}
