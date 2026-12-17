import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";

/**
 * Paridad de contratos que ningún compilador ve completos:
 *
 * - Todo `id` enlazado desde TS existe en el HTML (`dom.ts` castea con `as`
 *   sin chequeo de nulo: un renombre compila verde y explota en runtime).
 * - `Params` (85 campos) es un espejo manual Rust↔TS: si un campo se omite
 *   en `currentParams`, el backend lo rellena con su default **y lo persiste**
 *   (bug ya ocurrido una vez). Estos tests convierten esa clase de error en
 *   un rojo de CI, sin necesidad de cargar Tauri ni DOM.
 */

const read = (relative: string) =>
  readFileSync(new URL(relative, import.meta.url), "utf8");

const domTs = read("./dom.ts");
const mainTs = read("./main.ts");
const indexHtml = read("../index.html");
const paramsRs = read("../src-tauri/src/params.rs").replace(/\r\n/g, "\n");
const libRs = read("../src-tauri/src/params_apply.rs");
const typesTs = read("./types.ts");

function sliceBetween(text: string, start: string, end: string): string {
  const from = text.indexOf(start);
  const to = end === "" ? text.length : text.indexOf(end, from);
  if (from === -1 || to === -1) throw new Error(`no se encontró el tramo ${start}…${end}`);
  return text.slice(from, to);
}

function captureAll(text: string, pattern: RegExp): string[] {
  return [...text.matchAll(pattern)].map((m) => m[1]);
}

function tsParamsFields(): string[] {
  const block = sliceBetween(typesTs, "export type Params = {", "export type FormatSnapshot");
  return captureAll(block, /^ {2}(\w+):/gm);
}

describe("paridad de ids TS↔HTML", () => {
  test("todo id enlazado desde TS existe en index.html", () => {
    const htmlIds = new Set(captureAll(indexHtml, / id="([^"]+)"/g));
    const linked = new Set([
      ...captureAll(domTs, /\$\<[^>]*\>\("([^"]+)"\)/g),
      ...captureAll(mainTs, /\$\<[^>]*\>\("([^"]+)"\)/g),
    ]);
    const missing = [...linked].filter((id) => !htmlIds.has(id));
    expect(missing).toEqual([]);
  });
});

describe("paridad de Params Rust↔TS", () => {
  test("los campos coinciden en ambos lenguajes", () => {
    const rustBlock = sliceBetween(paramsRs, "pub(crate) struct Params {", "\n}\n");
    // Si alguien agrega un rename de serde, el espejo por nombre deja de
    // valer: que el test obligue a revisar el mapeo en vez de fallar mudo.
    expect(rustBlock).not.toContain("rename");
    const rustFields = new Set(captureAll(rustBlock, /pub\(crate\) (\w+):/g));
    const tsFields = new Set(tsParamsFields());
    const onlyRust = [...rustFields].filter((f) => !tsFields.has(f));
    const onlyTs = [...tsFields].filter((f) => !rustFields.has(f));
    expect({ onlyRust, onlyTs }).toEqual({ onlyRust: [], onlyTs: [] });
  });

  test("currentParams devuelve todos los campos (ninguno se pierde al persistir)", () => {
    const region = sliceBetween(mainTs, "function currentParams", "function syncSharedParams");
    // Claves del literal: `campo: valor` y las abreviadas `format,`/`template,`.
    const returned = new Set(captureAll(region, /^ {4}(\w+)(?::|,)/gm));
    const missing = tsParamsFields().filter((field) => !returned.has(field));
    expect(missing).toEqual([]);
  });

  test("todo campo tiene su volcado en fillParams/fillEditorial/fillEndScreen", () => {
    // Campos que legítimamente no se vuelcan desde `params` a un control:
    // - lyric_line_height/gap/tracking: los decide el manifiesto de la
    //   plantilla activa, no el proyecto.
    // - artwork_focus_*/artwork_h_*: el encuadre se sincroniza aparte
    //   (syncArtworkUi desde currentFraming), no en el volcado de parámetros.
    // - artwork_path/artwork_none/badge_path/editorial_logo_path: rutas que
    //   viven en el backend; la UI solo muestra su estado (syncArtworkUi,
    //   syncBadgeUi, syncLogoUi), nunca las escribe en un control.
    // - end_screen_show_zones/video_label/playlist_label: campos retirados de
    //   la UI; se conservan en el contrato y en el proyecto sin control propio.
    const exceptions = new Set([
      "lyric_line_height",
      "lyric_gap",
      "lyric_tracking",
      "artwork_focus_x",
      "artwork_focus_y",
      "artwork_zoom",
      "artwork_h_focus_x",
      "artwork_h_focus_y",
      "artwork_h_zoom",
      "artwork_path",
      "artwork_none",
      "badge_path",
      "editorial_logo_path",
      "end_screen_show_zones",
      "end_screen_video_label",
      "end_screen_playlist_label",
    ]);
    const region = sliceBetween(mainTs, "function fillParams", "function syncEndScreenUi");
    const readFields = new Set(captureAll(region, /params\.(\w+)/g));
    const missing = tsParamsFields().filter(
      (field) => !readFields.has(field) && !exceptions.has(field),
    );
    expect(missing).toEqual([]);
    // Y ninguna excepción queda obsoleta si el campo desaparece del tipo.
    const stale = [...exceptions].filter((field) => !tsParamsFields().includes(field));
    expect(stale).toEqual([]);
  });

  test("los campos compartidos entre formatos divergen solo en el conjunto conocido", () => {
    const tsRegion = sliceBetween(mainTs, "function syncSharedParams", "function captureFormatProfiles");
    const rustRegion = sliceBetween(libRs, "fn share_params", "fn ensure_format_profiles");
    const tsShared = new Set(captureAll(tsRegion, /target\.(\w+) =[^;\n]*source\./g));
    const rustShared = new Set(captureAll(rustRegion, /target\.(\w+) =[^;\n]*source\./g));
    const symmetric = [
      ...tsShared].filter((f) => !rustShared.has(f))
      .concat([...rustShared].filter((f) => !tsShared.has(f)))
      .sort();
    // Ambas listas deben coincidir: un campo compartido que se olvide en un
    // lado revierte ajustes del usuario al cambiar de formato.
    expect(symmetric).toEqual([]);
  });
});
