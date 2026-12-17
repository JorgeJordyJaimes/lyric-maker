import { readFileSync } from "node:fs";
import { describe, expect, test } from "vitest";

import { fontPreviewFamily } from "./font-preview";

const fontsRs = readFileSync(
  new URL("../../../crates/kumbia-render/src/fonts.rs", import.meta.url),
  "utf8",
);

function bundledFontIds(): string[] {
  const start = fontsRs.indexOf("pub const LYRIC_FONTS");
  const end = fontsRs.indexOf("];", start);
  if (start === -1 || end === -1) throw new Error("no se encontró LYRIC_FONTS");
  return [...fontsRs.slice(start, end).matchAll(/id: "([^"]+)"/g)].map(
    (match) => match[1],
  );
}

describe("vista previa de fuentes", () => {
  test("todas las fuentes empaquetadas tienen muestra tipográfica", () => {
    const ids = bundledFontIds();
    expect(ids.length).toBeGreaterThan(0);
    const missing = ids.filter((id) => fontPreviewFamily(id) === null);
    expect(missing).toEqual([]);
  });
});
