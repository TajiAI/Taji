// The details' Volume: no title, the session's volume beside the 30-day
// average, then a bar split between them. Off the watchlist row and `get/details`; a figure no source states is left
// out with its label, and with neither the section is.
import { compact } from "@taji/kit/desk/figures";

export default function Volume({ volume, avg }: { volume: number | null; avg: number | null }) {
  if (volume === null && avg === null) return null;
  return (
    <div className="dv" data-eid="details.volume">
      <div className="dv-head">
        {volume !== null && (
          <span>
            Volume<b>{compact(volume)}</b>
          </span>
        )}
        {avg !== null && (
          <span>
            Avg. volume (30D)<b>{compact(avg)}</b>
          </span>
        )}
      </div>
      {volume !== null && avg !== null && volume + avg > 0 && (
        <div className="dv-bar">
          <i style={{ width: `${(volume / (volume + avg)) * 100}%` }} />
        </div>
      )}
    </div>
  );
}
