// Portadas y fotos: se piden una sola vez por versión y se reducen antes de guardarlas.
import { api } from "./api";
import { bump, run, toast } from "./state.svelte";

const cache = new Map<string, Promise<string | null>>();

export function image(kind: "commission" | "member", id: number, version: string | null | undefined): Promise<string | null> {
  if (!version) return Promise.resolve(null);
  const key = `${kind}:${id}:${version}`;
  let p = cache.get(key);
  if (!p) {
    p = api.call<string | null>("image_get", { kind, id }).catch(() => (cache.delete(key), null));
    cache.set(key, p);
  }
  return p;
}

async function shrink(file: File, w: number, h: number): Promise<string> {
  const img = await createImageBitmap(file);
  const k = Math.max(w / img.width, h / img.height);
  const canvas = document.createElement("canvas");
  canvas.width = w;
  canvas.height = h;
  const g = canvas.getContext("2d")!;
  g.fillStyle = "#000";
  g.fillRect(0, 0, w, h);
  g.drawImage(img, (w - img.width * k) / 2, (h - img.height * k) / 2, img.width * k, img.height * k);
  img.close();
  return canvas.toDataURL("image/jpeg", 0.82);
}

/** Abre el selector de archivos, recorta al centro y guarda. */
export function pickImage(kind: "commission" | "member", id: number) {
  const input = document.createElement("input");
  input.type = "file";
  input.accept = "image/png,image/jpeg,image/webp";
  input.onchange = async () => {
    const f = input.files?.[0];
    if (!f) return;
    let data: string;
    try {
      data = await (kind === "commission" ? shrink(f, 640, 360) : shrink(f, 192, 192));
    } catch {
      return toast("No se pudo leer esa imagen", "error");
    }
    if ((await run(api.call("image_set", { kind, id, data }), "Imagen guardada")) !== undefined) bump();
  };
  input.click();
}

export async function removeImage(kind: "commission" | "member", id: number) {
  if ((await run(api.call("image_set", { kind, id, data: null }), "Imagen quitada")) !== undefined) bump();
}
