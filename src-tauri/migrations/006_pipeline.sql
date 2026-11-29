-- MisterCommissions · esquema v6: canalización de tickets por fases (resumible), idempotencia, vínculos estables
-- con Discord y métricas de cuota. No destructiva: solo añade columnas, tablas e índices y repara estados.
ALTER TABLE discord_tickets ADD COLUMN proc_state TEXT NOT NULL DEFAULT 'pending';
ALTER TABLE discord_tickets ADD COLUMN proc_phase TEXT;
ALTER TABLE discord_tickets ADD COLUMN proc_error TEXT;
ALTER TABLE discord_tickets ADD COLUMN proc_attempts INTEGER NOT NULL DEFAULT 0;
ALTER TABLE discord_tickets ADD COLUMN proc_retry_at TEXT;
ALTER TABLE discord_tickets ADD COLUMN proc_run_id INTEGER;
ALTER TABLE discord_tickets ADD COLUMN proc_updated_at TEXT;
ALTER TABLE discord_tickets ADD COLUMN analysis TEXT;
ALTER TABLE discord_tickets ADD COLUMN first_pending_at TEXT;
ALTER TABLE discord_tickets ADD COLUMN opener_avatar TEXT;
CREATE INDEX discord_tickets_proc ON discord_tickets(proc_state, proc_retry_at);

ALTER TABLE clients ADD COLUMN discord_user_id TEXT;
CREATE INDEX clients_discord_user ON clients(discord_user_id);
ALTER TABLE commissions ADD COLUMN discord_channel_id TEXT;
CREATE INDEX commissions_discord_channel ON commissions(discord_channel_id);
CREATE INDEX discord_messages_pending ON discord_messages(channel_id, processed, id);

-- Idempotencia entre ejecuciones: una operación del plan con la misma clave nunca se repite.
CREATE TABLE pipeline_ops (
  key TEXT PRIMARY KEY,
  ticket_id INTEGER NOT NULL,
  op TEXT NOT NULL,
  result TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX pipeline_ops_ticket ON pipeline_ops(ticket_id);

ALTER TABLE ai_requests ADD COLUMN cached_tokens INTEGER NOT NULL DEFAULT 0;
CREATE INDEX ai_requests_created ON ai_requests(created_at);

-- Vínculos ya conocidos: la comisión de cada ticket queda ligada a su canal.
UPDATE commissions SET discord_channel_id = (SELECT t.channel_id FROM discord_tickets t WHERE t.commission_id = commissions.id LIMIT 1)
 WHERE discord_channel_id IS NULL AND id IN (SELECT commission_id FROM discord_tickets WHERE commission_id IS NOT NULL);
UPDATE clients SET discord_user_id = (SELECT t.opener_id FROM discord_tickets t WHERE t.client_id = clients.id AND t.opener_id IS NOT NULL LIMIT 1)
 WHERE discord_user_id IS NULL AND id IN (SELECT client_id FROM discord_tickets WHERE client_id IS NOT NULL);

-- Estados reales. Reparación: los tickets cuyo agente se cortó (límite de pasos, error o revisión pendiente)
-- vuelven a analizarse completos; la reconciliación completa solo lo que falte, sin duplicar.
UPDATE discord_tickets SET proc_state = 'repair'
 WHERE inbox_id IN (
   SELECT i.id FROM inbox i LEFT JOIN ai_runs r ON r.id = i.run_id
   WHERE COALESCE(i.summary, '') LIKE '%límite de pasos%' OR COALESCE(r.summary, '') LIKE '%límite de pasos%'
      OR i.status IN ('error', 'needs_input') OR r.status IN ('error', 'needs_approval'));
UPDATE discord_tickets SET proc_state = 'processed' WHERE proc_state = 'pending' AND (summary IS NOT NULL OR inbox_id IS NOT NULL) AND pending = 0;
UPDATE discord_messages SET processed = 0 WHERE channel_id IN (SELECT channel_id FROM discord_tickets WHERE proc_state = 'repair');
UPDATE discord_tickets SET pending = MAX(pending, 1), due_at = NULL, proc_state = 'pending',
  proc_error = 'Reparación: el procesamiento anterior quedó incompleto; se reanaliza y se completa solo lo que falte.'
 WHERE proc_state = 'repair';
-- Los elementos de bandeja que quedaron «procesados» con el agente cortado pasan a requerir revisión.
UPDATE inbox SET status = 'needs_input' WHERE status = 'processed'
  AND (COALESCE(summary, '') LIKE '%límite de pasos%' OR run_id IN (SELECT id FROM ai_runs WHERE COALESCE(summary, '') LIKE '%límite de pasos%'));
UPDATE ai_runs SET status = 'partial' WHERE status = 'done' AND COALESCE(summary, '') LIKE '%límite de pasos%';
-- Lotes de Discord que esperaban en la bandeja antigua: pasan a la canalización nueva (no se procesan dos veces).
UPDATE discord_messages SET processed = 0 WHERE channel_id IN (
  SELECT t.channel_id FROM discord_tickets t JOIN inbox i ON i.id = t.inbox_id WHERE i.status IN ('pending', 'processing'));
UPDATE discord_tickets SET pending = MAX(pending, 1), due_at = NULL, proc_state = 'pending'
 WHERE inbox_id IN (SELECT id FROM inbox WHERE status IN ('pending', 'processing'));
UPDATE inbox SET status = 'ignored', summary = 'Sustituido por la canalización de tickets por fases.'
 WHERE source = 'discord' AND status IN ('pending', 'processing');
UPDATE inbox SET status = 'ignored', summary = 'Reparado por la canalización de tickets por fases.'
 WHERE source = 'discord' AND id IN (SELECT inbox_id FROM discord_tickets WHERE proc_error LIKE 'Reparación%');
