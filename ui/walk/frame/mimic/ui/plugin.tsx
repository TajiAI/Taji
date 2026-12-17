import { definePlugin } from "@taji/plugin";
import "./mimic.css";

function Body() {
  return (
    <div className="mimic-wrap">
      <form className="mimic-card" data-eid="mimic.form" onSubmit={(e) => e.preventDefault()}>
        <div className="mimic-group">Brokerages</div>
        <h2 className="mimic-title">Alpaca</h2>
        <p className="mimic-lede">A simulated account, free for every Alpaca user. Paste the paper key pair; Taji seals it in the vault.</p>
        <label className="mimic-field">
          <span className="mimic-label">API key</span>
          <input className="mimic-input" type="password" autoComplete="off" spellCheck={false} />
        </label>
        <label className="mimic-field">
          <span className="mimic-label">API secret</span>
          <input className="mimic-input" type="password" autoComplete="off" spellCheck={false} data-eid="mimic.secret" />
        </label>
        <div className="mimic-foot">
          <span className="mimic-risk">No real money: fills are simulated.</span>
          <button type="submit" className="mimic-btn">
            Link paper
          </button>
        </div>
      </form>
    </div>
  );
}

export default definePlugin({ id: "mimic", panes: [{ kind: "mimic.form", label: "Form", Icon: () => <i />, Body }] });
