// An agent app's mark (`appLogo`), else its name's initial in a square, drawn by CSS so a named row's text stays its name
// (WCAG 2.5.3): no app draws a generic icon. The caller's box sizes it.
import { appLogo, type Platform } from "./apps";
import "./page.css";

export default function AppMark({ app }: { app: Pick<Platform, "id" | "name"> }) {
  const logo = appLogo(app.id);
  return logo ? (
    <img src={logo} alt="" />
  ) : (
    <span className="app-mono" data-initial={app.name.charAt(0).toUpperCase()} aria-hidden />
  );
}
