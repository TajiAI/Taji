import { Component, type ErrorInfo, type ReactNode } from "react";

/** A body that throws (a plugin's, or the root's whole page) is reported (to `report`, if given) and draws `fallback` (nothing by default) in its place, and the window and the other bodies stand; no wrapper element. Keyed by what it holds, so another body gets a fresh one. */
export default class Contained extends Component<{ children: ReactNode; fallback?: (error: Error) => ReactNode; report?: (error: Error) => void }, { error: Error | null }> {
  override state: { error: Error | null } = { error: null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  override componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("taji ui: a body threw", error, info.componentStack);
    this.props.report?.(error);
  }
  override render() {
    const { error } = this.state;
    return error === null ? this.props.children : (this.props.fallback?.(error) ?? null);
  }
}
