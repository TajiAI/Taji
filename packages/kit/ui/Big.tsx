import { compact } from "../desk/figures";
import "./big.css";

export const Big = ({ n }: { n: number | null }) =>
  n === null ? <span className="cal-none">—</span> : (
    <>
      {compact(n)}
      <span className="cal-unit">USD</span>
    </>
  );
