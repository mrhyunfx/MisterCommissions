-- MisterCommissions · esquema v1. Dinero como TEXT decimal exacto (rust_decimal), fechas ISO 8601 locales.
CREATE TABLE settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE clients (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  avatar TEXT, discord TEXT, email TEXT, vgen TEXT,
  socials TEXT NOT NULL DEFAULT '[]',
  country TEXT, timezone TEXT, currency TEXT, payment_method TEXT, notes TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX clients_name ON clients(name);

CREATE TABLE categories (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  subcategories TEXT NOT NULL DEFAULT '[]',
  base_price TEXT, currency TEXT, est_hours TEXT, color TEXT, icon TEXT,
  addons TEXT NOT NULL DEFAULT '[]',
  template TEXT NOT NULL DEFAULT '[]',
  builtin INTEGER NOT NULL DEFAULT 0,
  sort INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);

CREATE TABLE commissions (
  id INTEGER PRIMARY KEY,
  code TEXT NOT NULL UNIQUE,
  title TEXT NOT NULL,
  client_id INTEGER REFERENCES clients(id),
  category_id INTEGER REFERENCES categories(id),
  subcategory TEXT, description TEXT,
  price TEXT, currency TEXT NOT NULL DEFAULT 'USD', deposit TEXT,
  requested_at TEXT, start_date TEXT, due_date TEXT,
  est_hours TEXT,
  priority TEXT NOT NULL DEFAULT 'normal',
  progress INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL DEFAULT 'received',
  refs TEXT NOT NULL DEFAULT '[]',
  links TEXT NOT NULL DEFAULT '[]',
  notes TEXT,
  revisions_included INTEGER, revisions_used INTEGER NOT NULL DEFAULT 0,
  owner TEXT,
  archived INTEGER NOT NULL DEFAULT 0,
  sort REAL NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX commissions_status ON commissions(status, deleted_at, archived);
CREATE INDEX commissions_client ON commissions(client_id);
CREATE INDEX commissions_due ON commissions(due_date);

CREATE TABLE tasks (
  id INTEGER PRIMARY KEY,
  commission_id INTEGER NOT NULL REFERENCES commissions(id) ON DELETE CASCADE,
  parent_id INTEGER REFERENCES tasks(id) ON DELETE CASCADE,
  title TEXT NOT NULL,
  hours TEXT, weight TEXT NOT NULL DEFAULT '1',
  done INTEGER NOT NULL DEFAULT 0,
  due_date TEXT,
  sort INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
CREATE INDEX tasks_commission ON tasks(commission_id, parent_id);

CREATE TABLE payments (
  id INTEGER PRIMARY KEY,
  commission_id INTEGER NOT NULL REFERENCES commissions(id),
  kind TEXT NOT NULL DEFAULT 'payment',
  gross TEXT NOT NULL, currency TEXT NOT NULL, method TEXT NOT NULL, date TEXT NOT NULL,
  platform_fee TEXT NOT NULL DEFAULT '0.00', tax TEXT NOT NULL DEFAULT '0.00',
  fx_rate TEXT, net TEXT NOT NULL,
  txn_id TEXT, receipt TEXT, notes TEXT,
  confirmed INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX payments_commission ON payments(commission_id);
CREATE INDEX payments_date ON payments(date);

CREATE TABLE refunds (
  id INTEGER PRIMARY KEY,
  commission_id INTEGER NOT NULL REFERENCES commissions(id),
  payment_id INTEGER REFERENCES payments(id),
  amount TEXT NOT NULL, currency TEXT NOT NULL, date TEXT NOT NULL,
  fx_rate TEXT, notes TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX refunds_commission ON refunds(commission_id);

CREATE TABLE expenses (
  id INTEGER PRIMARY KEY,
  date TEXT NOT NULL, description TEXT NOT NULL, category TEXT,
  amount TEXT NOT NULL, currency TEXT NOT NULL, fx_rate TEXT,
  commission_id INTEGER REFERENCES commissions(id),
  notes TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX expenses_date ON expenses(date);

CREATE TABLE time_entries (
  id INTEGER PRIMARY KEY,
  commission_id INTEGER NOT NULL REFERENCES commissions(id) ON DELETE CASCADE,
  task_id INTEGER REFERENCES tasks(id) ON DELETE SET NULL,
  member TEXT,
  started_at TEXT NOT NULL, ended_at TEXT,
  notes TEXT,
  manual INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX time_commission ON time_entries(commission_id);
CREATE INDEX time_started ON time_entries(started_at);

CREATE TABLE services (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  category_id INTEGER REFERENCES categories(id),
  base_price TEXT, currency TEXT NOT NULL DEFAULT 'USD',
  duration_seconds INTEGER, revisions INTEGER, resolution TEXT,
  est_hours TEXT, conditions TEXT, deposit_pct TEXT,
  addons TEXT NOT NULL DEFAULT '[]',
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);

CREATE TABLE quotes (
  id INTEGER PRIMARY KEY,
  code TEXT NOT NULL UNIQUE,
  title TEXT NOT NULL,
  client_id INTEGER REFERENCES clients(id),
  service_id INTEGER REFERENCES services(id),
  lang TEXT NOT NULL DEFAULT 'es',
  items TEXT NOT NULL DEFAULT '[]',
  currency TEXT NOT NULL DEFAULT 'USD',
  deposit_pct TEXT, valid_until TEXT, conditions TEXT, notes TEXT,
  status TEXT NOT NULL DEFAULT 'draft',
  commission_id INTEGER REFERENCES commissions(id),
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);

CREATE TABLE attachments (
  id INTEGER PRIMARY KEY,
  commission_id INTEGER NOT NULL REFERENCES commissions(id) ON DELETE CASCADE,
  name TEXT NOT NULL, path TEXT NOT NULL, size INTEGER, mime TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
CREATE INDEX attachments_commission ON attachments(commission_id);

CREATE TABLE calendar_events (
  id INTEGER PRIMARY KEY,
  title TEXT NOT NULL,
  kind TEXT NOT NULL DEFAULT 'block',
  start_at TEXT NOT NULL, end_at TEXT,
  all_day INTEGER NOT NULL DEFAULT 1,
  repeat_weekly INTEGER NOT NULL DEFAULT 0, repeat_until TEXT,
  commission_id INTEGER REFERENCES commissions(id) ON DELETE CASCADE,
  notes TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);
CREATE INDEX events_start ON calendar_events(start_at);

CREATE TABLE exchange_rates (
  id INTEGER PRIMARY KEY,
  base TEXT NOT NULL, quote TEXT NOT NULL, rate TEXT NOT NULL,
  kind TEXT NOT NULL, source TEXT, date TEXT NOT NULL, fetched_at TEXT NOT NULL
);
CREATE INDEX rates_kind ON exchange_rates(kind, fetched_at);

CREATE TABLE fee_profiles (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL, method TEXT NOT NULL,
  pct TEXT NOT NULL DEFAULT '0', fixed_mxn TEXT NOT NULL DEFAULT '0.00', fixed_usd TEXT NOT NULL DEFAULT '0.00',
  intl_pct TEXT NOT NULL DEFAULT '0', fx_pct TEXT NOT NULL DEFAULT '0', vat_pct TEXT NOT NULL DEFAULT '0',
  source_url TEXT, source_date TEXT, notes TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT
);

CREATE TABLE ai_requests (
  id INTEGER PRIMARY KEY,
  created_at TEXT NOT NULL,
  action TEXT NOT NULL, model TEXT NOT NULL, input_hash TEXT NOT NULL,
  prompt_tokens INTEGER NOT NULL DEFAULT 0, completion_tokens INTEGER NOT NULL DEFAULT 0,
  cost TEXT, cost_estimated INTEGER NOT NULL DEFAULT 0,
  cached INTEGER NOT NULL DEFAULT 0,
  ok INTEGER NOT NULL, error TEXT, response TEXT
);
CREATE INDEX ai_hash ON ai_requests(input_hash, ok);
CREATE INDEX ai_created ON ai_requests(created_at);

CREATE TABLE activity_log (
  id INTEGER PRIMARY KEY,
  at TEXT NOT NULL, entity TEXT NOT NULL, entity_id INTEGER,
  action TEXT NOT NULL, detail TEXT
);
CREATE INDEX activity_entity ON activity_log(entity, entity_id);
