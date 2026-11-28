// Actualizaciones con tauri-plugin-updater: latest.json y firmas desde GitHub Releases (HTTPS + verificación Ed25519).
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { invoke } from "@tauri-apps/api/core";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { app, setSetting } from "./state.svelte";
import { isoDT } from "./fmt";

export const upd = $state({
  checking: false,
  available: null as null | { version: string; date?: string; notes?: string },
  downloading: false,
  downloaded: false,
  received: 0,
  total: 0,
  error: "",
  lastCheck: "" as string,
  upToDate: false,
});

let pending: Update | null = null;
let notifiedVersion = "";
let timer: ReturnType<typeof setInterval> | undefined;

async function notify(title: string, body: string) {
  try {
    let ok = await isPermissionGranted();
    if (!ok) ok = (await requestPermission()) === "granted";
    if (ok) sendNotification({ title, body });
  } catch {
    /* las notificaciones son opcionales */
  }
}

export async function checkUpdates(manual = false) {
  if (upd.checking || upd.downloading) return;
  upd.checking = true;
  upd.error = "";
  try {
    const u = await check({ timeout: 20000 });
    upd.lastCheck = isoDT(new Date());
    await setSetting("last_update_check", upd.lastCheck).catch(() => {});
    if (u) {
      pending = u;
      upd.available = { version: u.version, date: u.date, notes: u.body };
      upd.upToDate = false;
      if (notifiedVersion !== u.version) {
        notifiedVersion = u.version;
        notify("Actualización disponible", `MisterCommissions ${u.version} está lista para instalarse.`);
      }
      if (app.settings.update_auto_download && !upd.downloaded) await download();
    } else {
      upd.available = null;
      upd.upToDate = true;
    }
  } catch (e) {
    upd.error = manual ? `No se pudo comprobar: ${e}` : `La comprobación automática falló (${new Date().toLocaleString("es-MX")}): ${e}`;
  } finally {
    upd.checking = false;
  }
}

/** Descarga y verifica la firma; la instalación ocurre al reiniciar. */
export async function download() {
  if (!pending || upd.downloading || upd.downloaded) return;
  upd.downloading = true;
  upd.error = "";
  upd.received = 0;
  upd.total = 0;
  try {
    await pending.download((ev) => {
      if (ev.event === "Started") upd.total = ev.data.contentLength ?? 0;
      else if (ev.event === "Progress") upd.received += ev.data.chunkLength;
    });
    upd.downloaded = true;
    notify("Actualización descargada", "Reinicia MisterCommissions para aplicarla. Tus datos no se modifican.");
  } catch (e) {
    upd.error = `Falló la descarga o la verificación de la firma: ${e}`;
  } finally {
    upd.downloading = false;
  }
}

export async function installAndRestart() {
  if (!pending) return;
  try {
    if (!upd.downloaded) await download();
    if (!upd.downloaded) return;
    // En Windows el instalador cierra la app; el ayudante la reabre al terminar.
    await invoke("prepare_update_relaunch").catch(() => {});
    await pending.install();
    await relaunch();
  } catch (e) {
    upd.error = `No se pudo instalar: ${e}`;
  }
}

/** Comprobación al iniciar (diferida) y cada 6 horas mientras la app está abierta. */
export function startAutoCheck() {
  upd.lastCheck = app.settings.last_update_check ?? "";
  clearInterval(timer);
  if (!app.settings.update_auto_check) return;
  setTimeout(() => checkUpdates(false), 8000);
  timer = setInterval(() => checkUpdates(false), 6 * 3600 * 1000);
}
