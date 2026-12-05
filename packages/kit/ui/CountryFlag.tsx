import { codeOf } from "./countryCodes";
import "./flag.css";
// `?inline`: a data URI in dev and build alike, so a flag is never a request (flags/THIRD-PARTY.md names the set).
import AE from "./flags/ae.svg?inline";
import AR from "./flags/ar.svg?inline";
import AT from "./flags/at.svg?inline";
import AU from "./flags/au.svg?inline";
import BD from "./flags/bd.svg?inline";
import BE from "./flags/be.svg?inline";
import BG from "./flags/bg.svg?inline";
import BH from "./flags/bh.svg?inline";
import BR from "./flags/br.svg?inline";
import CA from "./flags/ca.svg?inline";
import CH from "./flags/ch.svg?inline";
import CL from "./flags/cl.svg?inline";
import CN from "./flags/cn.svg?inline";
import CO from "./flags/co.svg?inline";
import CY from "./flags/cy.svg?inline";
import CZ from "./flags/cz.svg?inline";
import DE from "./flags/de.svg?inline";
import DK from "./flags/dk.svg?inline";
import EE from "./flags/ee.svg?inline";
import EG from "./flags/eg.svg?inline";
import ES from "./flags/es.svg?inline";
import FI from "./flags/fi.svg?inline";
import FR from "./flags/fr.svg?inline";
import GB from "./flags/gb.svg?inline";
import GR from "./flags/gr.svg?inline";
import HK from "./flags/hk.svg?inline";
import HR from "./flags/hr.svg?inline";
import HU from "./flags/hu.svg?inline";
import ID from "./flags/id.svg?inline";
import IE from "./flags/ie.svg?inline";
import IL from "./flags/il.svg?inline";
import IN from "./flags/in.svg?inline";
import IS from "./flags/is.svg?inline";
import IT from "./flags/it.svg?inline";
import JP from "./flags/jp.svg?inline";
import KE from "./flags/ke.svg?inline";
import KR from "./flags/kr.svg?inline";
import KW from "./flags/kw.svg?inline";
import LK from "./flags/lk.svg?inline";
import LT from "./flags/lt.svg?inline";
import LU from "./flags/lu.svg?inline";
import LV from "./flags/lv.svg?inline";
import MA from "./flags/ma.svg?inline";
import MX from "./flags/mx.svg?inline";
import MY from "./flags/my.svg?inline";
import NG from "./flags/ng.svg?inline";
import NL from "./flags/nl.svg?inline";
import NO from "./flags/no.svg?inline";
import NZ from "./flags/nz.svg?inline";
import PE from "./flags/pe.svg?inline";
import PH from "./flags/ph.svg?inline";
import PK from "./flags/pk.svg?inline";
import PL from "./flags/pl.svg?inline";
import PT from "./flags/pt.svg?inline";
import QA from "./flags/qa.svg?inline";
import RO from "./flags/ro.svg?inline";
import RS from "./flags/rs.svg?inline";
import RU from "./flags/ru.svg?inline";
import SA from "./flags/sa.svg?inline";
import SE from "./flags/se.svg?inline";
import SG from "./flags/sg.svg?inline";
import SI from "./flags/si.svg?inline";
import SK from "./flags/sk.svg?inline";
import TH from "./flags/th.svg?inline";
import TN from "./flags/tn.svg?inline";
import TR from "./flags/tr.svg?inline";
import TW from "./flags/tw.svg?inline";
import US from "./flags/us.svg?inline";
import VE from "./flags/ve.svg?inline";
import VN from "./flags/vn.svg?inline";
import ZA from "./flags/za.svg?inline";

const SRC: Record<string, string> = {
  AE, AR, AT, AU, BD, BE, BG, BH, BR, CA, CH, CL, CN, CO, CY, CZ, DE, DK, EE, EG, ES, FI, FR, GB, GR, HK,
  HR, HU, ID, IE, IL, IN, IS, IT, JP, KE, KR, KW, LK, LT, LU, LV, MA, MX, MY, NG, NL, NO, NZ, PE, PH, PK, PL,
  PT, QA, RO, RS, RU, SA, SE, SG, SI, SK, TH, TN, TR, TW, US, VE, VN, ZA,
};

/** A country's round flag at `size` px (18 and 24, no ring); a country with no art a disc of its code. */
export default function CountryFlag({ country, size, label }: { country: string; size: number; label?: string }) {
  const code = codeOf(country);
  const src = SRC[code];
  return src ? (
    <img className="flag" src={src} width={size} height={size} alt={label ?? ""} data-code={code} />
  ) : (
    <i className="flag" style={{ width: size, height: size }} {...(label ? { role: "img", "aria-label": label } : { "aria-hidden": true })} data-code={code}>
      {code}
    </i>
  );
}
