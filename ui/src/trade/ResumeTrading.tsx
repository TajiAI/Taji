// `Resume trading…` beside the sentence that says trading is halted, and its confirm: the reason read there is the one sent, and a refusal is said in place.
import { useState } from "react";
import OrderConfirm from "@taji/kit/trade/Confirm";
import { said as sentenceOf } from "@taji/kit/trade/refusal";
import { Button } from "@taji/kit/liquikit/button";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { resumeTrading, type Halt } from "@taji/plugin/window";

export default function ResumeTrading({ halt, eid, className }: { halt: Halt; eid: string; className?: string }) {
  const [asking, setAsking] = useState(false);
  const [refused, refuse] = useSaid();
  const close = () => {
    setAsking(false);
    refuse(null);
  };
  const resume = async () => {
    const answer = await resumeTrading(halt.reason);
    if (answer.status === 200) close();
    else refuse(sentenceOf(answer.body));
  };
  return (
    <>
      <Button size="small" className={className} data-eid={`${eid}.resume`} onClick={() => setAsking(true)}>
        Resume trading…
      </Button>
      {asking && (
        <OrderConfirm open onClose={close} onConfirm={resume} title="Resume trading" eid={`${eid}.confirm`} keep="Cancel" act="Resume trading" tone="buy">
          <div>{halt.line}</div>
          <div>Check your positions and open orders at your brokerage first.</div>
          <Said as="div" role="alert" className="down" data-eid={`${eid}.refused`} said={refused} />
        </OrderConfirm>
      )}
    </>
  );
}
