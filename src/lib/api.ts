import { invoke } from "@tauri-apps/api/core";

export type Row = Record<string, any>;
export interface Page { rows: Row[]; total: number }
export interface Query {
  filters?: Record<string, unknown>;
  search?: string;
  order?: string;
  desc?: boolean;
  limit?: number;
  offset?: number;
  trash?: boolean;
}

/** Comandos nativos del escritorio; todo lo demás va por `call` (base local o servidor del equipo). */
const NATIVE = new Set([
  "app_info", "remote_info", "remote_login", "remote_local", "remote_resume", "remote_create_user", "remote_password", "remote_upload_local", "remote_sync",
  "open_path", "open_url", "open_data_dir",
]);
function invokeCmd<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  return NATIVE.has(cmd) ? invoke<T>(cmd, args) : invoke<T>("call", { cmd, args: args ?? {} });
}

/** Toda la lógica y validación vive en Rust; aquí solo se llama a los comandos. */
export const api = {
  list: (entity: string, query: Query = {}) => invokeCmd<Page>("entity_list", { entity, query }),
  get: (entity: string, id: number) => invokeCmd<Row>("entity_get", { entity, id }),
  save: (entity: string, data: Row) => invokeCmd<Row>("entity_save", { entity, data }),
  del: (entity: string, id: number) => invokeCmd<void>("entity_delete", { entity, id }),
  restore: (entity: string, id: number) => invokeCmd<void>("entity_restore", { entity, id }),
  purge: (entity: string, id: number) => invokeCmd<void>("entity_purge", { entity, id }),
  call: <T = any>(cmd: string, args?: Record<string, unknown>) => invokeCmd<T>(cmd, args),
};

/** Lista completa (paginando) para selectores; limitada a 2000 elementos. */
export async function all(entity: string, query: Query = {}): Promise<Row[]> {
  const out: Row[] = [];
  let offset = 0;
  while (out.length < 2000) {
    const p = await api.list(entity, { ...query, limit: 500, offset });
    out.push(...p.rows);
    offset += p.rows.length;
    if (!p.rows.length || offset >= p.total) break;
  }
  return out;
}
