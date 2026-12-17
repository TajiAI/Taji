import type { LucideIcon } from "lucide-react";

/** A lucide glyph: 22px in its 44px box, its stroke 1px on screen (24 units drawn at 44/48). */
export const lucide = (Icon: LucideIcon) => () => <Icon size={44} strokeWidth={48 / 44} viewBox="-12 -12 48 48" />;

/** A 28px icon box, the stroke kept at 1.5px, for a toolbar button's glyph. */
export const ICON = { size: 28, strokeWidth: 1.5, absoluteStrokeWidth: true };
