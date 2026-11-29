-- v5: estado de la comisión según los emojis del nombre del canal de Discord.
ALTER TABLE discord_tickets ADD COLUMN channel_status TEXT;
ALTER TABLE discord_tickets ADD COLUMN status_changed_at TEXT;
