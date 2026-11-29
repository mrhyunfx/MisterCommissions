/** Formato de cantidades (cadenas decimales exactas desde Rust), fechas y duraciones. */

export function money(v: string | number | null | undefined, ccy?: string | null, opts: { sign?: boolean } = {}): string {
  if (v === null || v === undefined || v === "") return "—";
  let s = String(v);
  let neg = s.startsWith("-");
  if (neg) s = s.slice(1);
  let [int, dec = ""] = s.split(".");
  dec = (dec + "00").slice(0, 2);
  int = int.replace(/\B(?=(\d{3})+(?!\d))/g, ",");
  const sign = neg ? "−" : opts.sign ? "+" : "";
  return `${sign}$${int}.${dec}${ccy ? " " + ccy : ""}`;
}

/** Suma de cadenas decimales con precisión de centavos (solo para totales de interfaz; los oficiales vienen de Rust). */
export function cents(v: string | null | undefined): bigint {
  if (!v) return 0n;
  const neg = v.trim().startsWith("-");
  const [i, d = ""] = v.replace("-", "").trim().split(".");
  const c = BigInt(i || "0") * 100n + BigInt((d + "00").slice(0, 2));
  return neg ? -c : c;
}
export function fromCents(c: bigint): string {
  const neg = c < 0n;
  const a = neg ? -c : c;
  return `${neg ? "-" : ""}${a / 100n}.${String(a % 100n).padStart(2, "0")}`;
}

const DF = new Intl.DateTimeFormat("es-MX", { day: "numeric", month: "short", year: "numeric" });
const DFS = new Intl.DateTimeFormat("es-MX", { day: "numeric", month: "short" });
const TF = new Intl.DateTimeFormat("es-MX", { hour: "2-digit", minute: "2-digit" });

export function parseDate(s: string | null | undefined): Date | null {
  if (!s) return null;
  const m = /^(\d{4})-(\d{2})-(\d{2})(?:[T ](\d{2}):(\d{2})(?::(\d{2}))?)?/.exec(s);
  if (!m) return null;
  return new Date(+m[1], +m[2] - 1, +m[3], +(m[4] ?? 0), +(m[5] ?? 0), +(m[6] ?? 0));
}
export function date(s: string | null | undefined, short = false): string {
  const d = parseDate(s);
  return d ? (short ? DFS : DF).format(d) : "—";
}
export function time(s: string | null | undefined): string {
  const d = parseDate(s);
  return d ? TF.format(d) : "";
}
export function dateTime(s: string | null | undefined): string {
  const d = parseDate(s);
  return d ? `${DFS.format(d)} · ${TF.format(d)}` : "—";
}
export function iso(d: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}
export function isoDT(d: Date): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${iso(d)}T${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}`;
}
export const today = () => iso(new Date());
export function addDays(d: Date, n: number): Date {
  const x = new Date(d);
  x.setDate(x.getDate() + n);
  return x;
}
export function daysUntil(s: string | null | undefined): number | null {
  const d = parseDate(s);
  if (!d) return null;
  const t = parseDate(today())!;
  return Math.round((d.getTime() - t.getTime()) / 86400000);
}
export function relDays(n: number | null): string {
  if (n === null) return "";
  if (n === 0) return "hoy";
  if (n === 1) return "mañana";
  if (n === -1) return "ayer";
  return n > 0 ? `en ${n} días` : `hace ${-n} días`;
}
export function duration(sec: number | null | undefined, clock = false): string {
  const s = Math.max(0, Math.floor(sec ?? 0));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  if (clock) return `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
  if (h === 0) return `${m} min`;
  return m ? `${h} h ${m} min` : `${h} h`;
}
export function hours(h: number | string | null | undefined): string {
  if (h === null || h === undefined || h === "") return "—";
  const n = typeof h === "string" ? parseFloat(h) : h;
  return `${Math.round(n * 10) / 10} h`;
}
export function bytes(n: number | null | undefined): string {
  if (!n) return "0 B";
  const u = ["B", "KB", "MB", "GB"];
  let i = 0;
  let x = n;
  while (x >= 1024 && i < u.length - 1) {
    x /= 1024;
    i++;
  }
  return `${x.toFixed(i ? 1 : 0)} ${u[i]}`;
}

export const STATUS_COLOR: Record<string, string> = {
  received: "amber",
  pending_confirmation: "amber",
  awaiting_payment: "orange",
  queued: "",
  in_progress: "blue",
  in_review: "violet",
  changes_requested: "orange",
  paused: "",
  finished: "green",
  delivered: "teal",
  cancelled: "red",
};
export const FIN_COLOR: Record<string, string> = {
  no_record: "",
  unverified: "amber",
  unpaid: "",
  deposit: "amber",
  partial: "blue",
  paid: "green",
  partial_refund: "orange",
  refunded: "red",
};
export const PRIORITY_COLOR: Record<string, string> = { low: "", normal: "", high: "orange", urgent: "red" };
export const SEGMENT_COLOR: Record<string, string> = { nuevo: "blue", recurrente: "violet", frecuente: "green", inactivo: "" };
