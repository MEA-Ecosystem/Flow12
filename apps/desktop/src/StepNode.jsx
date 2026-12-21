import { useContext, useEffect } from "react";
import { Handle, Position, useUpdateNodeInternals } from "@xyflow/react";
import { KINDS, outputsOf, subWorkflowSummary, summary } from "./kinds";
import { WorkflowsContext } from "./WorkflowsContext";
import Icon from "./icons";

const STATUS_ICON = { success: "check", failed: "x" };
const STATUS_TITLE = { running: "Sedang berjalan", success: "Berhasil", failed: "Gagal" };

export default function StepNode({ id, data, selected }) {
  const kind = KINDS[data.form.type];
  const { list } = useContext(WorkflowsContext);
  const isSub = data.form.type === "SubWorkflow";
  const child = isSub ? list.find((w) => w.id === data.form.workflow_id) : null;
  const text = isSub ? subWorkflowSummary(data.form, child) : summary(data.form);
  const missing = isSub && !child;
  const status = data.status;
  const outputs = outputsOf(data.form);
  const branched = outputs.length > 1;
  const many = outputs.length > 2;
  // Jumlah handle bisa berubah (jalur Parallel, nilai Pilih jalur); beri tahu React Flow.
  const updateNodeInternals = useUpdateNodeInternals();
  const handleKey = outputs.map((o) => o.id).join("|");
  useEffect(() => {
    updateNodeInternals(id);
  }, [id, handleKey, updateNodeInternals]);
  return (
    <div
      className={`step step-${kind.group} ${branched ? "has-branches" : ""} ${many ? "has-many-branches" : ""} ${selected ? "is-selected" : ""} ${status ? `is-${status}` : ""}`}
      style={many ? { minHeight: 48 + outputs.length * 24 } : undefined}
    >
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
        <div className={`step-sub ${missing ? "is-warn" : ""}`} title={isSub && child ? `Workflow asli: ${child.name}` : text}>
          {text}
        </div>
      )}

      {branched ? (
        outputs.map((o, i) => {
          // Condition punya posisi tetap (34% / 74%); jalur lain dibagi rata.
          const top = data.form.type === "Condition" ? (i === 0 ? 34 : 74) : ((i + 1) / (outputs.length + 1)) * 100;
          return (
            <span key={o.id}>
              <Handle id={o.id} type="source" position={Position.Right} style={{ top: `${top}%` }} />
              <span className={`branch branch-${o.id}`} style={{ top: `${top + 2}%` }} title={o.label}>
                {o.label}
              </span>
            </span>
          );
        })
      ) : (
        <Handle id="out" type="source" position={Position.Right} />
      )}
    </div>
  );
}
