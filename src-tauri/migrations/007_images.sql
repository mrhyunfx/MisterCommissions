-- v7: imágenes pequeñas (portadas de comisiones y fotos de integrantes) dentro de la base, para que viajen con la
-- instantánea del servidor y las vean los dos integrantes. Solo añade una tabla.
CREATE TABLE images (
  kind TEXT NOT NULL,
  ref_id INTEGER NOT NULL,
  data TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  PRIMARY KEY (kind, ref_id)
);
