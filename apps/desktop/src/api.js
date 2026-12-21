// Jembatan ke backend Tauri. Di browser biasa (tanpa Tauri) dipakai
// backend tiruan di memori, untuk pengembangan UI.

const inTauri = typeof window !== "undefined" && window.__TAURI_INTERNALS__;
export const isTauri = Boolean(inTauri);

let backend;
async function load() {
  if (!backend) {
    if (inTauri) {
      const { invoke } = await import("@tauri-apps/api/core");
      backend = (name, args) => invoke(name, args);
    } else {
      backend = (await import("./mockBackend")).default;
    }
  }
  return backend;
}

export const api = new Proxy(
  {},
  {
    get:
      (_, name) =>
      async (args = {}) =>
        (await load())(name, args),
  },
);

/** Dialog pilih file. Hanya ada di dalam aplikasi Tauri. */
export const canUseFiles = Boolean(inTauri);

export async function pickSavePath(defaultPath) {
  const { save } = await import("@tauri-apps/plugin-dialog");
  return save({ defaultPath, filters: [{ name: "Workflow Flow12", extensions: ["json"] }] });
}

export async function pickOpenPath() {
  const { open } = await import("@tauri-apps/plugin-dialog");
  return open({ multiple: false, filters: [{ name: "Workflow Flow12", extensions: ["json"] }] });
}

export async function pickFolder() {
  const { open } = await import("@tauri-apps/plugin-dialog");
  return open({ directory: true, multiple: false });
}
