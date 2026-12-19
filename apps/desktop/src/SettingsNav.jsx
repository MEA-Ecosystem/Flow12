import Icon from "./icons";

/** Satu baris menu yang membuka sub-halaman. */
export function NavRow({ icon, title, hint, onClick }) {
  return (
    <button type="button" className="nav-row" onClick={onClick}>
      {icon && (
        <span className="nav-row-ico">
          <Icon name={icon} size={18} />
        </span>
      )}
      <span className="nav-row-text">
        <strong>{title}</strong>
        {hint && <span>{hint}</span>}
      </span>
      <Icon name="chevronRight" size={16} className="nav-row-chev" />
    </button>
  );
}

/** Kepala sub-halaman: tombol kembali + judul. */
export function NavHead({ backLabel, title, onBack }) {
  return (
    <div className="nav-head">
      <button type="button" className="nav-back" onClick={onBack}>
        <Icon name="chevronRight" size={15} />
        {backLabel}
      </button>
      <h2 className="nav-title">{title}</h2>
    </div>
  );
}
