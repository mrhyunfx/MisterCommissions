-- v4: cola persistente del agente. Cuando se agota la cuota gratuita, el elemento queda pendiente hasta retry_at.
ALTER TABLE inbox ADD COLUMN retry_at TEXT;
CREATE INDEX inbox_retry ON inbox(status, retry_at);
