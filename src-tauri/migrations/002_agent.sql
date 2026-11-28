-- MisterCommissions · esquema v2: equipo, planificación por integrante, recordatorios, bandeja de entrada y agente IA.
CREATE TABLE members (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  skills TEXT NOT NULL DEFAULT '[]',
  weekday_hours TEXT NOT NULL DEFAULT '[4,4,4,4,4,0,0]',
  max_week_hours TEXT,
  color TEXT,
  is_owner INTEGER NOT NULL DEFAULT 0,
  notes TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);

-- Disponibilidad temporal ("esta semana solo una hora al día").
CREATE TABLE availability (
  id INTEGER PRIMARY KEY,
  member_id INTEGER REFERENCES members(id) ON DELETE CASCADE,
  start_date TEXT NOT NULL, end_date TEXT NOT NULL,
  hours_per_day TEXT NOT NULL,
  note TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);

ALTER TABLE tasks ADD COLUMN member_id INTEGER REFERENCES members(id) ON DELETE SET NULL;
ALTER TABLE tasks ADD COLUMN depends_on INTEGER REFERENCES tasks(id) ON DELETE SET NULL;
ALTER TABLE tasks ADD COLUMN skill TEXT;
ALTER TABLE tasks ADD COLUMN scheduled_date TEXT;
ALTER TABLE tasks ADD COLUMN notes TEXT;

ALTER TABLE commissions ADD COLUMN video_seconds INTEGER;
ALTER TABLE commissions ADD COLUMN complexity TEXT;
ALTER TABLE commissions ADD COLUMN materials TEXT NOT NULL DEFAULT 'unknown';
ALTER TABLE commissions ADD COLUMN awaiting_client INTEGER NOT NULL DEFAULT 0;
ALTER TABLE commissions ADD COLUMN pending_info TEXT NOT NULL DEFAULT '[]';
ALTER TABLE commissions ADD COLUMN member_id INTEGER REFERENCES members(id) ON DELETE SET NULL;

ALTER TABLE calendar_events ADD COLUMN member_id INTEGER REFERENCES members(id) ON DELETE CASCADE;

CREATE TABLE reminders (
  id INTEGER PRIMARY KEY,
  title TEXT NOT NULL,
  due_at TEXT NOT NULL,
  commission_id INTEGER REFERENCES commissions(id) ON DELETE CASCADE,
  member_id INTEGER REFERENCES members(id) ON DELETE SET NULL,
  done INTEGER NOT NULL DEFAULT 0,
  notified INTEGER NOT NULL DEFAULT 0,
  notes TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX reminders_due ON reminders(done, due_at);

CREATE TABLE inbox (
  id INTEGER PRIMARY KEY,
  source TEXT NOT NULL DEFAULT 'manual',
  sender TEXT,
  content TEXT NOT NULL,
  image TEXT,
  content_hash TEXT NOT NULL,
  external_id TEXT,
  status TEXT NOT NULL DEFAULT 'pending',
  summary TEXT,
  run_id INTEGER,
  commission_id INTEGER REFERENCES commissions(id) ON DELETE SET NULL,
  client_id INTEGER REFERENCES clients(id) ON DELETE SET NULL,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX inbox_status ON inbox(status, created_at);
CREATE UNIQUE INDEX inbox_external ON inbox(source, external_id) WHERE external_id IS NOT NULL;

CREATE TABLE ai_runs (
  id INTEGER PRIMARY KEY,
  source TEXT NOT NULL,
  input TEXT NOT NULL,
  mode TEXT NOT NULL,
  status TEXT NOT NULL,
  summary TEXT,
  error TEXT,
  turns INTEGER NOT NULL DEFAULT 0,
  prompt_tokens INTEGER NOT NULL DEFAULT 0,
  completion_tokens INTEGER NOT NULL DEFAULT 0,
  cost TEXT,
  created_at TEXT NOT NULL,
  finished_at TEXT
);

CREATE TABLE ai_actions (
  id INTEGER PRIMARY KEY,
  run_id INTEGER NOT NULL REFERENCES ai_runs(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  tool TEXT NOT NULL,
  args TEXT NOT NULL,
  args_hash TEXT NOT NULL,
  status TEXT NOT NULL,
  reason TEXT,
  result TEXT,
  undo TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX ai_actions_run ON ai_actions(run_id, seq);
CREATE INDEX ai_actions_status ON ai_actions(status);
