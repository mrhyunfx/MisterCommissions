// Preferencias de este equipo (apariencia y avisos). No viajan al servidor: cada integrante tiene las suyas.
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { isPermissionGranted, requestPermission, sendNotification } from "@tauri-apps/plugin-notification";
import { api } from "./api";
import { app } from "./state.svelte";

const DEFAULTS = {
  accent: "blue",
  scale: 100,
  animations: true,
  reduced: matchMedia("(prefers-reduced-motion: reduce)").matches,
  n_new: true,
  n_message: true,
  n_due: true,
  n_late: true,
  n_reminder: true,
  sound: false,
  volume: 50,
  me: 0,
};

function load(): typeof DEFAULTS {
  try {
    return { ...DEFAULTS, ...JSON.parse(localStorage.getItem("mc.prefs") ?? "{}") };
  } catch {
    return { ...DEFAULTS };
  }
}

export const prefs = $state(load());

export function setPref<K extends keyof typeof DEFAULTS>(k: K, v: (typeof DEFAULTS)[K]) {
  prefs[k] = v;
  try {
    localStorage.setItem("mc.prefs", JSON.stringify(prefs));
  } catch {}
  if (k === "scale") applyScale();
  else applyLook();
}

export function applyLook() {
  const d = document.documentElement.dataset;
  d.accent = prefs.accent;
  d.motion = !prefs.animations ? "off" : prefs.reduced ? "reduced" : "full";
}

/** Zoom nativo del webview: texto nítido y posiciones correctas. En el navegador de pruebas, zoom de CSS. */
export async function applyScale() {
  try {
    await getCurrentWebview().setZoom(prefs.scale / 100);
  } catch {
    document.documentElement.style.zoom = String(prefs.scale / 100);
  }
}

/** Duración de una transición con movimiento (0 si el usuario lo redujo o apagó). */
export const ms = (n: number) => (prefs.animations && !prefs.reduced ? n : 0);

export function chime() {
  if (!prefs.volume) return;
  try {
    const ctx = new AudioContext();
    const gain = ctx.createGain();
    gain.connect(ctx.destination);
    gain.gain.setValueAtTime((prefs.volume / 100) * 0.25, ctx.currentTime);
    gain.gain.exponentialRampToValueAtTime(0.001, ctx.currentTime + 0.5);
    [660, 990].forEach((f, i) => {
      const o = ctx.createOscillator();
      o.frequency.value = f;
      o.connect(gain);
      o.start(ctx.currentTime + i * 0.11);
      o.stop(ctx.currentTime + 0.5);
    });
    setTimeout(() => ctx.close(), 800);
  } catch {
    /* sin audio */
  }
}

export async function desktopNotify(title: string, body: string) {
  try {
    let ok = await isPermissionGranted();
    if (!ok) ok = (await requestPermission()) === "granted";
    if (ok) sendNotification({ title, body });
  } catch {
    /* las notificaciones son opcionales */
  }
}

let checking = false;
/** Compara los avisos que calcula Rust con los ya mostrados en este equipo. La primera vez solo los memoriza. */
export async function checkAlerts() {
  if (checking) return;
  checking = true;
  try {
    const s: any = await api.call("summary", { since: null });
    const raw = localStorage.getItem("mc.alerts");
    const seen = new Set<string>(raw ? JSON.parse(raw) : []);
    const fresh = (s.alerts as any[]).filter((a) => !seen.has(a.key));
    // Los recordatorios vencidos avisan aunque sea la primera vez; lo demás ya existía antes de instalar.
    const show = fresh.filter((a) => (raw !== null || a.kind === "reminder") && prefs[`n_${a.kind}` as keyof typeof DEFAULTS]);
    localStorage.setItem("mc.alerts", JSON.stringify([...seen, ...fresh.map((a) => a.key)].slice(-600)));
    if (!show.length) return;
    if (app.settings.notify) {
      for (const a of show.slice(0, 3)) await desktopNotify(a.title, a.body);
      if (show.length > 3) await desktopNotify("MisterCommissions", `Y ${show.length - 3} avisos más.`);
    }
    if (prefs.sound) chime();
  } catch {
    /* sin base de datos o sin conexión: se reintenta en la siguiente vuelta */
  } finally {
    checking = false;
  }
}
