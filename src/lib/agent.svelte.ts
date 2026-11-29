// Estado del agente en la interfaz: estado, ejecución abierta en el panel y acciones sobre propuestas.
import { listen } from "@tauri-apps/api/event";
import { api, type Row } from "./api";
import { bump, toast } from "./state.svelte";

export const agent = $state({
  status: null as null | { busy: boolean; mode: string; has_key: boolean; pending_approvals: number; inbox_open: number },
  running: false,
  open: null as null | { run: Row; actions: Row[]; check: Row },
});

export async function refreshAgent() {
  try {
    agent.status = await api.call("agent_status");
  } catch {
    /* sin base de datos */
  }
}

let started = false;
export function startAgentEvents() {
  if (started) return;
  started = true;
  refreshAgent();
  listen("agent-changed", () => {
    bump();
    refreshAgent();
    if (agent.open) openRun(agent.open.run.id, false);
  });
}

export async function ask(text: string, image: string | null = null) {
  if (!text.trim() || agent.running) return;
  agent.running = true;
  try {
    agent.open = await api.call("agent_chat", { text, image });
    bump();
  } catch (e) {
    toast(String(e), "error");
  } finally {
    agent.running = false;
    refreshAgent();
  }
}

export async function openRun(id: number, show = true) {
  const r = await api.call<any>("agent_run", { id });
  if (show || agent.open) agent.open = r;
}

export async function approve(ids: number[]) {
  try {
    const res: Row[] = await api.call("agent_approve", { ids });
    const failed = res.filter((r) => r.result?.ok === false);
    toast(failed.length ? `Aplicadas ${res.length - failed.length}; fallaron ${failed.length}: ${failed[0].result.error}` : `Aplicadas ${res.length} acción(es)`, failed.length ? "error" : "ok");
  } catch (e) {
    toast(String(e), "error");
  }
}
export async function reject(ids: number[]) {
  await api.call("agent_reject", { ids }).catch((e) => toast(String(e), "error"));
  toast("Propuesta descartada");
}
export async function undo(ids: number[]) {
  try {
    const msgs: string[] = await api.call("agent_undo", { ids });
    toast(msgs.join(" · ") || "Nada que deshacer", msgs.some((m) => m.startsWith("No se")) ? "error" : "ok");
  } catch (e) {
    toast(String(e), "error");
  }
}

export const TOOL_LABEL: Record<string, string> = {
  find_client: "Buscar cliente", create_client: "Crear cliente", update_client: "Actualizar cliente",
  find_commission: "Consultar comisiones", create_commission: "Crear comisión", update_commission: "Actualizar comisión",
  categorize_commission: "Clasificar comisión", create_task: "Crear tarea", update_task: "Editar tarea", complete_task: "Completar tarea",
  assign_team_member: "Asignar responsable", get_team_availability: "Consultar disponibilidad", set_availability: "Ajustar disponibilidad",
  update_member: "Cambiar horario de integrante", schedule_task: "Programar tarea", reschedule_task: "Reprogramar tarea",
  check_new_commission_fit: "Comprobar si cabe un trabajo nuevo", get_workload: "Consultar carga de trabajo", organize_schedule: "Organizar calendario", get_pending_payments: "Consultar pagos pendientes",
  register_payment_claim: "Registrar pago declarado (sin verificar)", create_reminder: "Crear recordatorio",
  calculate_project_estimate: "Estimar horas", generate_daily_summary: "Resumen diario", generate_weekly_summary: "Resumen semanal",
  detect_deadline_conflicts: "Detectar conflictos de entrega", get_project_history: "Consultar historial", record_change_request: "Registrar cambio del cliente",
  link_discord_ticket: "Vincular ticket de Discord",
  get_discord_tickets: "Consultar tickets de Discord",
};
export const WRITE_TOOLS = new Set([
  "create_client", "update_client", "create_commission", "update_commission", "categorize_commission", "create_task", "update_task", "complete_task",
  "assign_team_member", "set_availability", "update_member", "schedule_task", "reschedule_task", "organize_schedule", "register_payment_claim",
  "create_reminder", "record_change_request",
]);

/** Markdown mínimo y seguro (escapa HTML): negritas, viñetas, títulos y tablas simples como texto. */
export function md(s: string | null | undefined): string {
  if (!s) return "";
  const esc = s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  return esc
    .split("\n")
    .map((l) => {
      let x = l.replace(/\*\*(.+?)\*\*/g, "<b>$1</b>").replace(/`([^`]+)`/g, "<code>$1</code>").replace(/\*(\S[^*]*?)\*/g, "<i>$1</i>");
      if (/^\s*#{1,4}\s/.test(x)) return `<div class="mh">${x.replace(/^\s*#+\s/, "")}</div>`;
      if (/^\s*\|?\s*-{3,}/.test(x)) return "";
      if (/^\s*\|/.test(x)) return `<div class="mt">${x.replace(/^\s*\||\|\s*$/g, "").split("|").map((c) => `<span>${c.trim()}</span>`).join("")}</div>`;
      if (/^\s*[-•·]\s/.test(x)) return `<div class="ml" style="padding-left:${Math.min(3, Math.floor((l.match(/^\s*/)?.[0].length ?? 0) / 2)) * 14 + 14}px">${x.replace(/^\s*[-•·]\s/, "")}</div>`;
      return x.trim() ? `<div>${x}</div>` : `<div class="sp"></div>`;
    })
    .join("");
}
