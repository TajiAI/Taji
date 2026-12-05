import type { ReactNode, Ref } from "react";
import type { GlassTheme, LensProfile } from "./glass";

export type GlassOptions = {
	theme?: GlassTheme;
	lens?: Partial<LensProfile>;
	liquid?: number;
};

export type Segment = {
	value: string;
	label: ReactNode;
	disabled?: boolean;
};

export function toSegment(option: string | Segment): Segment {
	return typeof option === "string" ? { value: option, label: option } : option;
}

export function cx(...names: Array<string | false | null | undefined>) {
	return names.filter(Boolean).join(" ");
}

export function mergeRefs<T>(...refs: Array<Ref<T> | undefined>) {
	return (element: T | null) => {
		for (const ref of refs) {
			if (typeof ref === "function") ref(element);
			else if (ref) ref.current = element;
		}
	};
}

const tokens = new Map<string, number>();

/**
 * A numeric token (px, ms); 0 where no stylesheet is loaded (the server renderer, a test's bare document).
 * Read once: the tokens are constants of `:root`, and a read forces a style pass on every render.
 */
export function tokenNumber(name: string) {
	const known = tokens.get(name);
	if (known !== undefined) return known;
	if (typeof getComputedStyle === "undefined") return 0;
	const value = parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name)) || 0;
	if (value) tokens.set(name, value);
	return value;
}
