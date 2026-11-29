-- MisterCommissions · esquema v3: integración de Discord por Gateway (tickets, caché de mensajes, publicaciones del bot).
ALTER TABLE members ADD COLUMN discord_id TEXT;
ALTER TABLE inbox ADD COLUMN context TEXT;

-- Un ticket = un canal o hilo de Discord (identificador único), vinculado a un cliente y una comisión.
CREATE TABLE discord_tickets (
  id INTEGER PRIMARY KEY,
  channel_id TEXT NOT NULL UNIQUE,
  guild_id TEXT NOT NULL,
  parent_id TEXT,
  name TEXT NOT NULL,
  kind TEXT NOT NULL DEFAULT 'channel',
  status TEXT NOT NULL DEFAULT 'open',
  client_id INTEGER REFERENCES clients(id) ON DELETE SET NULL,
  commission_id INTEGER REFERENCES commissions(id) ON DELETE SET NULL,
  opener_id TEXT,
  opener_name TEXT,
  opener_handle TEXT,
  last_message_id INTEGER,
  last_client_at TEXT,
  last_team_at TEXT,
  pending INTEGER NOT NULL DEFAULT 0,
  due_at TEXT,
  inbox_id INTEGER REFERENCES inbox(id) ON DELETE SET NULL,
  retries INTEGER NOT NULL DEFAULT 0,
  summary TEXT,
  missing TEXT NOT NULL DEFAULT '[]',
  problems TEXT NOT NULL DEFAULT '[]',
  changes TEXT NOT NULL DEFAULT '[]',
  waiting_on TEXT,
  notice_sent INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX discord_tickets_due ON discord_tickets(pending, due_at);

-- Caché local de mensajes: la sincronización es incremental (cursor = último id) y la IA solo ve lo nuevo.
CREATE TABLE discord_messages (
  id INTEGER PRIMARY KEY,
  channel_id TEXT NOT NULL,
  author_id TEXT,
  author_name TEXT,
  role TEXT NOT NULL,
  content TEXT NOT NULL,
  attachments TEXT NOT NULL DEFAULT '[]',
  created_at TEXT NOT NULL,
  edited_at TEXT,
  deleted INTEGER NOT NULL DEFAULT 0,
  relevant INTEGER NOT NULL DEFAULT 0,
  processed INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX discord_messages_channel ON discord_messages(channel_id, id);

-- Publicaciones del bot en el canal administrativo: una clave por aviso para no repetirlos.
CREATE TABLE discord_posts (
  key TEXT PRIMARY KEY,
  at TEXT NOT NULL
);
