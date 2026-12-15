import { Handle, Position } from "@xyflow/react";
import { KINDS, summary } from "./kinds";
import Icon from "./icons";

const STATUS_ICON = { success: "check", failed: "x" };
const STATUS_TITLE = { running: "Sedang berjalan", success: "Berhasil", failed: "Gagal" };

export default function StepNode({ data, selected }) {
  const kind = KINDS[data.form.type];
  const text = summary(data.form);
  const status = data.status;
  return (
    <div className={`step step-${kind.group} ${data.form.type === "Condition" ? "has-branches" : ""} ${selected ? "is-selected" : ""} ${status ? `is-${status}` : ""}`}>
      {!data.isEntry && <Handle type="target" position={Position.Left} />}

      <div className="step-head">
        <span className="step-chip">
          <Icon name={kind.icon} size={17} />
        </span>
        <div className="step-titles">
          <div className="step-label">{data.label}</div>
          <div className="step-kind">{data.isEntry ? `Pemicu · ${kind.title}` : kind.title}</div>
        </div>
      </div>
      {status && (
        <span className={`step-badge badge-${status}`} title={STATUS_TITLE[status]}>
          {status === "running" ? <Icon name="loader" size={12} strokeWidth={3} className="spin" /> : <Icon name={STATUS_ICON[status]} size={12} strokeWidth={3} />}
        </span>
      )}
      {text && (
        <div className="step-sub" title={text}>
          {text}
        </div>
      )}

      {data.form.type === "Condition" ? (
        <>
          <Handle id="true" type="source" position={Position.Right} style={{ top: "34%" }} />
          <span className="branch branch-true">ya</span>
          <Handle id="false" type="source" position={Position.Right} style={{ top: "74%" }} />
          <span className="branch branch-false">tidak</span>
        </>
      ) : (
        <Handle id="out" type="source" position={Position.Right} />
      )}
    </div>
  );
}
