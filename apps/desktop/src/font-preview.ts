// Previsualización de las familias del selector. Se carga solo la cara
// Regular de cada familia para identificar la tipografía; el fotograma real
// sigue usando todas las caras desde el motor Rust.
const PREVIEW_FACES: Record<string, string> = {
  montserrat: new URL(
    "../../../templates/EDITORIAL_BASE/fonts/Montserrat-Regular.ttf",
    import.meta.url,
  ).href,
  archivo_black: new URL(
    "../../../assets/fonts/ArchivoBlack-Regular.ttf",
    import.meta.url,
  ).href,
  sora: new URL(
    "../../../templates/LYRICS_BASE/fonts/Sora-Regular.ttf",
    import.meta.url,
  ).href,
  league_spartan: new URL(
    "../../../assets/fonts/LeagueSpartan-Regular.ttf",
    import.meta.url,
  ).href,
  manrope: new URL(
    "../../../templates/LYRICS_BASE/fonts/Manrope-Regular.ttf",
    import.meta.url,
  ).href,
  space_grotesk: new URL(
    "../../../templates/LYRICS_BASE/fonts/SpaceGrotesk-Regular.ttf",
    import.meta.url,
  ).href,
  dmsans: new URL(
    "../../../templates/LYRICS_BASE/fonts/DMSans-Regular.ttf",
    import.meta.url,
  ).href,
  inter: new URL(
    "../../../assets/fonts/Inter-Regular.ttf",
    import.meta.url,
  ).href,
  roboto: new URL(
    "../../../assets/fonts/Roboto-Regular.ttf",
    import.meta.url,
  ).href,
  source_sans_3: new URL(
    "../../../assets/fonts/SourceSans3-Regular.ttf",
    import.meta.url,
  ).href,
  lilita_one: new URL(
    "../../../assets/fonts/LilitaOne-Regular.ttf",
    import.meta.url,
  ).href,
  shrikhand: new URL(
    "../../../assets/fonts/Shrikhand-Regular.ttf",
    import.meta.url,
  ).href,
  chicle: new URL(
    "../../../assets/fonts/Chicle-Regular.ttf",
    import.meta.url,
  ).href,
  titan_one: new URL(
    "../../../assets/fonts/TitanOne-Regular.ttf",
    import.meta.url,
  ).href,
  luckiest_guy: new URL(
    "../../../assets/fonts/LuckiestGuy-Regular.ttf",
    import.meta.url,
  ).href,
  bangers: new URL(
    "../../../assets/fonts/Bangers-Regular.ttf",
    import.meta.url,
  ).href,
  knewave: new URL(
    "../../../assets/fonts/Knewave-Regular.ttf",
    import.meta.url,
  ).href,
  permanent_marker: new URL(
    "../../../assets/fonts/PermanentMarker-Regular.ttf",
    import.meta.url,
  ).href,
  paytone_one: new URL(
    "../../../assets/fonts/PaytoneOne-Regular.ttf",
    import.meta.url,
  ).href,
  righteous: new URL(
    "../../../assets/fonts/Righteous-Regular.ttf",
    import.meta.url,
  ).href,
  anton: new URL(
    "../../../assets/fonts/Anton-Regular.ttf",
    import.meta.url,
  ).href,
  bungee: new URL(
    "../../../templates/LYRICS_BASE/fonts/Bungee-Regular.ttf",
    import.meta.url,
  ).href,
  sniglet: new URL(
    "../../../templates/LYRICS_BASE/fonts/Sniglet-ExtraBold.ttf",
    import.meta.url,
  ).href,
};

const CSS_FAMILIES: Record<string, string> = {
  montserrat: "KumbiaPreview-Montserrat",
  archivo_black: "KumbiaPreview-ArchivoBlack",
  sora: "KumbiaPreview-Sora",
  league_spartan: "KumbiaPreview-LeagueSpartan",
  manrope: "KumbiaPreview-Manrope",
  space_grotesk: "KumbiaPreview-SpaceGrotesk",
  dmsans: "KumbiaPreview-DMSans",
  inter: "KumbiaPreview-Inter",
  roboto: "KumbiaPreview-Roboto",
  source_sans_3: "KumbiaPreview-SourceSans3",
  lilita_one: "KumbiaPreview-LilitaOne",
  shrikhand: "KumbiaPreview-Shrikhand",
  chicle: "KumbiaPreview-Chicle",
  titan_one: "KumbiaPreview-TitanOne",
  luckiest_guy: "KumbiaPreview-LuckiestGuy",
  bangers: "KumbiaPreview-Bangers",
  knewave: "KumbiaPreview-Knewave",
  permanent_marker: "KumbiaPreview-PermanentMarker",
  paytone_one: "KumbiaPreview-PaytoneOne",
  righteous: "KumbiaPreview-Righteous",
  anton: "KumbiaPreview-Anton",
  bungee: "KumbiaPreview-Bungee",
  sniglet: "KumbiaPreview-Sniglet",
};

export function installFontPreviews() {
  if (document.getElementById("kumbia-font-previews")) return;
  const style = document.createElement("style");
  style.id = "kumbia-font-previews";
  style.textContent = Object.entries(PREVIEW_FACES)
    .map(
      ([id, url]) =>
        `@font-face{font-family:"${CSS_FAMILIES[id]}";src:url("${url}") format("truetype");` +
        "font-style:normal;font-weight:400;font-display:swap;}",
    )
    .join("\n");
  document.head.appendChild(style);
}

/** Familia CSS para la muestra; `null` si la fuente no tiene archivo de vista previa. */
export function fontPreviewFamily(id: string): string | null {
  if (id === "system:Helvetica Neue") {
    // Si Windows no la tiene, la muestra usa Inter, igual que el motor.
    return `"Helvetica Neue", "KumbiaPreview-Inter", sans-serif`;
  }
  if (id.startsWith("system:")) return `"${id.slice(7)}", sans-serif`;
  return CSS_FAMILIES[id] ? `"${CSS_FAMILIES[id]}"` : null;
}
