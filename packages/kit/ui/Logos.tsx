import Logo from "./Logo";
import "./logo.css";

export function Logos({ symbols }: { symbols: string[] }) {
  return (
    <span className="nw-logos" aria-hidden>
      {symbols.slice(0, 4).map((one) => (
        <Logo key={one} symbol={one} cls="equity" size={18} />
      ))}
    </span>
  );
}
