import { useEffect, useState } from "react";
import { api } from "./api";

/** Tombol mematikan alarm, muncul di mana pun selama alarm berbunyi. */
export function AlarmBanner() {
  const [ringing, setRinging] = useState(false);
  useEffect(() => {
    const timer = setInterval(() => api.alarm_ringing().then(setRinging).catch(() => {}), 2000);
    return () => clearInterval(timer);
  }, []);
  if (!ringing) return null;
  return (
    <div className="toast toast-error alarm-banner" role="alert">
      <span>Alarm: ada workflow yang gagal</span>
      <button className="btn btn-small" onClick={() => api.silence_alarm().then(() => setRinging(false))}>
        Matikan alarm
      </button>
    </div>
  );
}

export function AlertSettings({ onError }) {
  const [settings, setSettings] = useState(null);
  useEffect(() => {
    api.get_alerts().then(setSettings).catch(onError);
  }, []);
  if (!settings) return null;

  const update = (patch) => {
    const next = { ...settings, ...patch };
    setSettings(next);
    api.set_alerts({ settings: next }).catch(onError);
  };

  return (
    <div className="alert-settings">
      <label>
        Saat workflow gagal
        <select value={settings.mode} onChange={(e) => update({ mode: e.target.value })}>
          <option value="off">Diam</option>
          <option value="notify">Notifikasi saja</option>
          <option value="alarm">Alarm + notifikasi</option>
        </select>
      </label>
      {settings.mode === "alarm" && (
        <label>
          Alarm berhenti sendiri (menit)
          <input type="number" min="1" max="60" value={settings.alarm_minutes}
            onChange={(e) => update({ alarm_minutes: Math.max(1, Number(e.target.value) || 1) })} />
        </label>
      )}
      <label>
        Perintah tambahan (opsional, mis. kirim ke HP)
        <input className="mono" value={settings.command} onChange={(e) => update({ command: e.target.value })} />
      </label>
      <button className="btn btn-small" onClick={() => api.test_alert().catch(onError)}>
        Tes peringatan
      </button>
    </div>
  );
}
