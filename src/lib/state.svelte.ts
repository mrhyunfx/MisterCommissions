import { api, type Row } from "./api";

export type PageId =
  | "inbox" | "discord" | "dashboard" | "commissions" | "clients" | "calendar" | "time" | "finance"
  | "quotes" | "calculators" | "assistant" | "archive" | "settings";

export interface Toast { id: number; text: string; kind: "info" | "ok" | "error" }

export const app = $state({
  page: "dashboard" as PageId,
  pageArgs: {} as Record<string, any>,
  schema: null as any,
  settings: {} as Record<string, any>,
  info: null as any,
  toasts: [] as Toast[],
  drawer: null as null | { id: number; tab?: string },
  paletteOpen: false,
  sidebarCollapsed: false,
  running: [] as Row[],
  categories: [] as Row[],
  /** Se incrementa tras cualquier guardado para que las vistas recarguen. */
  version: 0,
});

let tid = 0;
export function toast(text: string, kind: Toast["kind"] = "info") {
  const id = ++tid;
  app.toasts.push({ id, text, kind });
  setTimeout(() => (app.toasts = app.toasts.filter((t) => t.id !== id)), kind === "error" ? 7000 : 3200);
}

/** Ejecuta una promesa mostrando errores (mensajes de Rust ya en español). */
export async function run<T>(p: Promise<T>, ok?: string): Promise<T | undefined> {
  try {
    const r = await p;
    if (ok) toast(ok, "ok");
    return r;
  } catch (e) {
    toast(String(e), "error");
    return undefined;
  }
}

export function bump() {
  app.version++;
}

export function go(page: PageId, args: Record<string, any> = {}) {
  app.page = page;
  app.pageArgs = args;
  app.paletteOpen = false;
}

export function openCommission(id: number, tab?: string) {
  app.drawer = { id, tab };
}

export function entity(name: string): any {
  return app.schema?.entities.find((e: any) => e.name === name);
}
export function col(entityName: string, c: string): any {
  return entity(entityName)?.cols.find((x: any) => x.name === c);
}
export function opts(entityName: string, c: string): [string, string][] {
  return col(entityName, c)?.options ?? [];
}
export function optLabel(entityName: string, c: string, v: string | null | undefined): string {
  if (!v) return "—";
  return opts(entityName, c).find((o) => o[0] === v)?.[1] ?? v;
}
export function finLabel(code: string): string {
  return app.schema?.fin_status.find((f: [string, string]) => f[0] === code)?.[1] ?? code;
}

export async function loadSettings() {
  app.settings = await api.call("settings_get");
  applyTheme();
}
export async function setSetting(key: string, value: unknown) {
  await api.call("settings_set", { key, value });
  app.settings[key] = value;
  if (key === "theme") applyTheme();
  bump();
}
export function applyTheme() {
  const t = app.settings.theme ?? "dark";
  const dark = t === "dark" || (t === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
  document.documentElement.dataset.theme = dark ? "dark" : "light";
  // La barra nativa y los controles del sistema siguen el tema elegido.
  document.documentElement.style.colorScheme = dark ? "dark" : "light";
}

export async function loadCategories() {
  app.categories = (await api.list("categories", { limit: 500 })).rows;
}
export async function refreshRunning() {
  app.running = await api.call("timer_running");
}
