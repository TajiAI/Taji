// A filing opened in Taji, over the whole window as the viewer or in a right drawer over the Financials (a
// statement period's filing): its head (form, company, filed, SEC acceptance, accession, Open on SEC), a rail of the
// filing's own sections (an 8-K's items), and the picked section's text, read one section at a time. No generated
// summary: Taji embeds no agent.
import { Dialog } from "@base-ui/react/dialog";
import { ExternalLink, X } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode, type Ref } from "react";
import { Unserved, useRows } from "@taji/plugin";
import "./filings.css";
import { acceptedWords, CHANGES, dayWords, formName, rowsOf, type Filing, type Section } from "@taji/kit/filings/rows";
import IconAct from "@taji/kit/ui/IconAct";
import { actClass } from "@taji/kit/ui/Act";

/** The picked section: its text, a 10-K's risk factors changed, or, where it could not be read, a pointer to SEC. */
function Text({ filing, section }: { filing: Filing; section: Section }) {
  if (section.id === CHANGES)
    return (
      <>
        <h2>{section.title}</h2>
        <p className="fl-diff-against">{section.prior_filed ? `Against the ${filing.form} filed ${dayWords(section.prior_filed)}` : `No earlier ${filing.form} to compare against.`}</p>
        <h3>Added</h3>
        {section.added.map((p, i) => (
          <p key={i} className="fl-diff" data-diff="added">
            {p}
          </p>
        ))}
        <h3>Removed</h3>
        {section.removed.map((p, i) => (
          <p key={i} className="fl-diff" data-diff="removed">
            {p}
          </p>
        ))}
      </>
    );
  return (
    <>
      <h2>{section.title}</h2>
      {section.text === null ? (
        <p className="fl-diff-against">
          This section could not be read here.{" "}
          {filing.url && (
            <a href={filing.url} target="_blank" rel="noreferrer">
              The filing's own text is on SEC.
            </a>
          )}
        </p>
      ) : (
        section.text.split(/\n\s*\n/).map((p, i) => <p key={i}>{p}</p>)
      )}
    </>
  );
}

/** The modal the viewer and the Financials' drawers share, `word` a drawer's own over it: the page behind inert, focus in, Esc or an outside press closes. */
export function Overlay({ label, drawer, word = "Filings", eid, closeEid, onClose, ref, children }: { label: string; drawer?: boolean; word?: string; eid?: string; closeEid: string; onClose: () => void; ref?: Ref<HTMLDivElement>; children: ReactNode }) {
  return (
    <Dialog.Root open onOpenChange={(open) => !open && onClose()}>
      <Dialog.Portal>
        <Dialog.Popup ref={ref} className="fl-viewer" data-drawer={drawer || undefined} data-eid={eid} aria-label={label}>
          {drawer && <div className="fl-drawer-word">{word}</div>}
          <IconAct className="fl-x" label="Close" eid={closeEid} icon={X} onClick={onClose} />
          {children}
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

export function Viewer({ filing, onClose, drawer }: { filing: Filing; onClose: () => void; drawer?: boolean }) {
  const at = `accession=${encodeURIComponent(filing.accession)}`;
  const contents = useRows("filing_sections", at);
  const sections = rowsOf<Section>(contents.data);
  const [picked, setPicked] = useState<string | null>(null);
  const shown = picked ?? sections[0]?.id ?? null;
  const read = useRows("filing_sections", shown ? `${at}&section=${encodeURIComponent(shown)}` : null);
  const section = rowsOf<Section>(read.data)[0];
  const pane = useRef<HTMLDivElement>(null);
  // Each section opens at its top.
  const opened = useRef<string | null>(null);
  useEffect(() => {
    if (opened.current === shown) return;
    opened.current = shown;
    pane.current?.scrollTo({ top: 0 });
  });
  return (
    <Overlay ref={pane} label={`${filing.company ?? filing.cik} ${filing.form}`} drawer={drawer} eid="filings.viewer" closeEid="filings.viewer.close" onClose={onClose}>
      <div className="fl-col">
        <div className="fl-vhead">
          <div>
            <h1 className="fl-h">
              {filing.company ?? filing.cik}, {formName(filing.form)}
            </h1>
            <div className="fl-meta">
              <span className="fl-form">{filing.form}</span>
              {filing.period && <span>Period ending {dayWords(filing.period)}</span>}
              {filing.filed && <span>Filed {dayWords(filing.filed)}</span>}
              <span>Accepted {acceptedWords(filing.knowable_utc)}</span>
              <span>Accession {filing.accession}</span>
            </div>
          </div>
          {filing.url && (
            <a className={actClass(undefined, "fl-sec")} href={filing.url} target="_blank" rel="noreferrer" data-eid="filings.sec">
              Open on SEC <ExternalLink size={14} strokeWidth={1.75} />
            </a>
          )}
        </div>
        <div className="fl-doc">
          <nav className="fl-rail" aria-label="Sections" data-eid="filings.rail">
            {sections.map((one) => (
              <button key={one.id} type="button" className="fl-railrow" data-level={one.level ?? 1} aria-current={one.id === shown || undefined} onClick={() => setPicked(one.id)}>
                {one.title}
              </button>
            ))}
          </nav>
          <article className="fl-text" data-eid="filings.text">
            {section ? (
              <Text filing={filing} section={section} />
            ) : (
              !contents.pending && !read.pending && <Unserved label={shown ? "This section" : "This filing's sections"} product="filing_sections" error={read.error ?? contents.error} />
            )}
          </article>
        </div>
      </div>
    </Overlay>
  );
}
