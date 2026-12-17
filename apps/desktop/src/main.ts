import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { confirm as confirmDialog, open, save } from "@tauri-apps/plugin-dialog";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getVersion } from "@tauri-apps/api/app";
import { relaunch } from "@tauri-apps/plugin-process";
import { check } from "@tauri-apps/plugin-updater";
import { fontPreviewFamily, installFontPreviews } from "./font-preview";
import {
  isContentLine,
  isNoteLine,
  mmss,
  mmssPrecise,
  plainTextFromLines,
  truncateLine,
} from "./lyrics-text";
import {
  logoCenterFromBox,
  logoResetValues,
  logoSliderValues,
  usesLogoParams,
} from "./logo-layout";
import {
  PREVIEW_QUALITY_KEY,
  parsePreviewQuality,
  previewQualityNote,
  previewWidthFor,
  type PreviewQuality,
} from "./preview-quality";
import {
  decimalsFromStep,
  formatDelta,
  formatRangeValue,
  isAtDefault,
  snapRangeValue,
} from "./slider-field";

import { $, el } from "./dom";
import type {
  ApplyResult,
  ClipSummary,
  EditorLine,
  EditorialPalette,
  FamilyTypeProfiles,
  FontCatalog,
  FontOption,
  FormatProfiles,
  GapPlan,
  LyricsState,
  MarkAction,
  Meta,
  MetaOverride,
  Params,
  ProjectView,
  ResetResult,
  RockolaCue,
  RockolaLine,
  RockolaProject,
  RockolaSegment,
  RockolaView,
  TagSaveResult,
  TemplateOption,
  TypeProfile,
} from "./types";


/* --- pestañas del inspector ----------------------------------------------- */

type TabName = "cancion" | "diseno" | "letra" | "salida" | "rockola";

const TAB_NAMES: readonly TabName[] = ["cancion", "diseno", "letra", "salida", "rockola"];

const tabButtons = {
  cancion: $<HTMLButtonElement>("tab-cancion"),
  diseno: $<HTMLButtonElement>("tab-diseno"),
  letra: $<HTMLButtonElement>("tab-letra"),
  salida: $<HTMLButtonElement>("tab-salida"),
  rockola: $<HTMLButtonElement>("tab-rockola"),
} as Record<TabName, HTMLButtonElement>;

const tabPanels = {
  cancion: $<HTMLElement>("panel-cancion"),
  diseno: $<HTMLElement>("panel-diseno"),
  letra: $<HTMLElement>("panel-letra"),
  salida: $<HTMLElement>("panel-salida"),
  rockola: $<HTMLElement>("panel-rockola"),
} as Record<TabName, HTMLElement>;

/** Pestaña activa: se recuerda durante la sesión y no se persiste. */
let activeTab: TabName = "cancion";

/** Documento activo en la ventana: una canción con letra o una rockola. */
type AppMode = "song" | "rockola";
let mode: AppMode = "song";

function showTab(name: TabName) {
  // En modo rockola las pestañas de canción quedan fuera de servicio.
  if (mode === "rockola" && name !== "rockola") return;
  activeTab = name;
  for (const tab of TAB_NAMES) {
    const selected = tab === name;
    tabPanels[tab].classList.toggle("hidden", !selected);
    tabButtons[tab].setAttribute("aria-selected", selected ? "true" : "false");
    tabButtons[tab].tabIndex = selected ? 0 : -1;
  }
}

for (const tab of TAB_NAMES) {
  tabButtons[tab].addEventListener("click", () => showTab(tab));
}

/** Flechas ←/→: recorren las pestañas cíclicamente y las activan (roving tabindex).
 *
 * La barra espaciadora activa la pestaña enfocada (botón nativo) y no debe
 * llegar al handler global de reproducción: se corta aquí.
 */
document.querySelector<HTMLElement>(".tabs")?.addEventListener("keydown", (event) => {
  if (event.key === " ") {
    event.stopPropagation();
    return;
  }
  if (event.key !== "ArrowRight" && event.key !== "ArrowLeft") return;
  event.preventDefault();
  const available = TAB_NAMES.filter((tab) => !tabButtons[tab].disabled);
  if (available.length <= 1) return;
  const step = event.key === "ArrowRight" ? 1 : -1;
  const index = Math.max(0, available.indexOf(activeTab));
  const next = available[(index + step + available.length) % available.length];
  showTab(next);
  tabButtons[next].focus();
});

showTab("cancion");

const audio = new Audio();
audio.preload = "auto";
installFontPreviews();

/* --- tema claro/oscuro ---------------------------------------------------- */
/* El `<head>` ya aplicó el tema guardado antes del primer paint; aquí solo
   se sincroniza el botón y se persiste cada cambio. */

const THEME_KEY = "kumbia.theme";
type ThemeName = "dark" | "light";

function applyTheme(theme: ThemeName) {
  document.documentElement.dataset.theme = theme;
  const pressed = theme === "light";
  el.themeToggle.setAttribute("aria-pressed", String(pressed));
  const label = pressed ? "Cambiar a modo oscuro" : "Cambiar a modo claro";
  el.themeToggle.setAttribute("aria-label", label);
  el.themeToggle.title = label;
}

applyTheme(document.documentElement.dataset.theme === "light" ? "light" : "dark");
el.themeToggle.addEventListener("click", () => {
  const next: ThemeName =
    document.documentElement.dataset.theme === "light" ? "dark" : "light";
  applyTheme(next);
  try {
    localStorage.setItem(THEME_KEY, next);
  } catch {
    // Sin persistencia manda la sesión actual.
  }
});

/* --- actualizaciones ------------------------------------------------------ */
/* Al arrancar se busca en silencio; el botón de Salida → Avanzado busca con
   aviso explícito. Sin conexión o sin endpoint publicado, silencio. */

async function checkForUpdates(manual: boolean) {
  let update;
  try {
    update = await check();
  } catch {
    if (manual) setStatus("No se pudo buscar actualizaciones (¿sin conexión?).", "error");
    return;
  }
  if (!update) {
    if (manual) {
      try {
        setStatus(`Estás al día (v${await getVersion()}).`, "ok");
      } catch {
        setStatus("Estás al día.", "ok");
      }
    }
    return;
  }
  let confirmed = false;
  try {
    confirmed = await confirmDialog(
      `Hay una versión ${update.version} disponible (tienes la ${update.currentVersion}).\n\n` +
        "¿Descargarla e instalarla ahora? La aplicación se cerrará y volverá a abrir.",
      {
        title: "Actualización disponible",
        kind: "info",
        okLabel: "Actualizar",
        cancelLabel: "Ahora no",
      },
    );
  } catch {
    return;
  }
  if (!confirmed) return;
  let downloaded = 0;
  let total = 0;
  try {
    await update.downloadAndInstall((event) => {
      if (event.event === "Started") {
        total = event.data.contentLength ?? 0;
      } else if (event.event === "Progress") {
        downloaded += event.data.chunkLength;
        const pct = total > 0 ? ` (${Math.round((downloaded / total) * 100)} %)` : "";
        setStatus(`Descargando actualización${pct}…`);
      }
    });
    setStatus("Actualización instalada. Reiniciando…", "ok");
    await relaunch();
  } catch (e) {
    setStatus(`No se pudo instalar la actualización: ${e}`, "error");
  }
}

void checkForUpdates(false);
el.checkUpdates.addEventListener("click", () => void checkForUpdates(true));

let project: ProjectView | null = null;
let templates: TemplateOption[] = [];
let fontCatalog: FontCatalog = { bundled: [], system: [] };
let metaOverrides: Record<string, MetaOverride> = {};
let subscribeUrl: string | null = null;
let tiktokUrl: string | null = null;
let editorialPalettes: EditorialPalette[] = [];
type FamilyKey = string;
/** Familias declaradas en `templates/familias/`, cargadas con `list_families`. */
type FamilyInfo = {
  id: string;
  label: string;
  desc: string;
  font_note: string;
  fonts: string[];
  lyric_styles: string[];
  palettes: string[];
  underlines: string[];
};
let families: FamilyInfo[] = [];
let familyProfiles: FamilyTypeProfiles = {};
let activeFamily: FamilyKey = "chicha";
let lastOut: string | null = null;
let saving: number | null = null;
let frameRequest = 0;
let inFlight = false;
let pendingFrame: number | null = null;
let exporting = false;
let exportKind: "clip" | "rockola" = "clip";
let exportStartedAt = 0;
let exportAudioContext: AudioContext | null = null;

function ensureExportAudio(): AudioContext | null {
  try {
    exportAudioContext ??= new AudioContext();
    if (exportAudioContext.state === "suspended") void exportAudioContext.resume();
    return exportAudioContext;
  } catch {
    return null;
  }
}

/** Campana breve al terminar la exportación; vale para cualquier plantilla. */
function playExportDoneSound() {
  const ctx = ensureExportAudio();
  if (!ctx) return;
  const start = ctx.currentTime + 0.02;
  for (const [offset, frequency, duration] of [
    [0, 880, 0.16],
    [0.14, 1318.5, 0.34],
  ] as const) {
    const oscillator = ctx.createOscillator();
    const gain = ctx.createGain();
    oscillator.type = "sine";
    oscillator.frequency.value = frequency;
    const begin = start + offset;
    const end = begin + duration;
    gain.gain.setValueAtTime(0.0001, begin);
    gain.gain.exponentialRampToValueAtTime(0.16, begin + 0.02);
    gain.gain.exponentialRampToValueAtTime(0.0001, end);
    oscillator.connect(gain).connect(ctx.destination);
    oscillator.start(begin);
    oscillator.stop(end + 0.02);
  }
}

function formatEta(seconds: number): string {
  const total = Math.max(0, Math.ceil(seconds));
  if (total < 60) return `${total} s`;
  return `${Math.floor(total / 60)}:${String(total % 60).padStart(2, "0")}`;
}
let playing = false;

let ffmpegOk = true;

let editorLines: EditorLine[] = [];
let editorSource: "tag" | "manual" = "tag";
let editorHasTag = false;
let editorHasManual = false;
let editorCurrent = -1;
let markHistory: MarkAction[] = [];
let pendingGapPlan: GapPlan | null = null;
let gapReturnFocus: HTMLElement | null = null;
let lyricsDirty = false;
let lyricsRevision = 0;
let lyricsSaveChain: Promise<void> = Promise.resolve();
let lyricsClock: number | null = null;
let lyricsScrubbing = false;
/// Texto del panel izquierdo pendiente de convertir en líneas.
let linesSyncPending = false;
let linesSyncTimer: number | null = null;
/// Descarta lecturas viejas cuando el usuario sigue escribiendo.
let linesSyncToken = 0;

const HEX_COLOR = /^#[0-9a-f]{6}$/i;
const hexOr = (value: string, fallback: string) =>
  HEX_COLOR.test(value) ? value : fallback;

/** Lee un número de un control acotado al rango que acepta el backend. */
function boundedNumber(
  input: HTMLInputElement,
  min: number,
  max: number,
  fallback: number,
): number {
  const raw = Number(input.value);
  if (input.value.trim() === "" || !Number.isFinite(raw)) return fallback;
  return Math.min(max, Math.max(min, raw));
}

/** Un color "auto" deja que la paleta del estilo mande en la letra. */
function setLyricColor(value: string) {
  const auto = !HEX_COLOR.test(value);
  el.pLyricColor.dataset.auto = auto ? "1" : "0";
  el.pLyricColor.value = auto ? "#ffffff" : value;
  el.lyricColorAuto.disabled = auto;
}

function familyOf(template: TemplateOption | undefined): FamilyKey {
  // La familia declarada en el manifiesto manda; los booleanos de backdrop
  // quedan como derivación de compatibilidad.
  if (template?.family) return template.family;
  if (template?.editorial) return "editorial";
  if (template?.gradient) return "lyrics";
  return "chicha";
}

/** Identidad de una familia, desde `templates/familias/<id>.json`. */
function familyInfo(family: FamilyKey): {
  label: string;
  desc: string;
  fontNote: string;
} {
  const f = families.find((x) => x.id === family);
  return f
    ? { label: f.label, desc: f.desc, fontNote: f.font_note }
    : { label: family, desc: "", fontNote: "" };
}

/** Menús de una familia: estilos, paletas y subrayados, desde sus datos.
 * Los tres vacíos = la familia no usa el sistema de color de letra.
 */
function familyMenus(family: FamilyKey): {
  styles: string[];
  palettes: string[];
  underlines: string[];
} {
  const f = families.find((x) => x.id === family);
  return {
    styles: f?.lyric_styles ?? [],
    palettes: f?.palettes ?? [],
    underlines: f?.underlines ?? [],
  };
}

function metaOverrideFor(field: string): MetaOverride {
  return metaOverrides[field] ?? { color: null };
}

function syncMetaAdjust() {
  const field = el.metaAdjustField.value;
  const value = metaOverrideFor(field);
  el.metaAdjustAuto.checked = value.color === null;
  el.metaAdjustColor.value = value.color ?? "#F4EFE2";
}

function setMetaOverride(patch: Partial<MetaOverride>) {
  const field = el.metaAdjustField.value;
  const current = metaOverrideFor(field);
  const next = { ...current, ...patch };
  if (next.color === null) {
    delete metaOverrides[field];
  } else {
    metaOverrides[field] = next;
  }
  scheduleSave(120);
}

const STYLE_LABELS: Record<string, string> = {
  gradient: "Degradado",
  solid: "Color plano",
  neon: "Neón",
  shadow: "Sombra dura",
};

const PALETTE_LABELS: Record<string, string> = {
  chicha: "Chicha",
  fuego: "Fuego",
  lima: "Lima",
  oceano: "Océano",
  violeta: "Violeta",
  dorado: "Dorado",
  cine: "Cine",
};

const UNDERLINE_LABELS: Record<string, string> = {
  brush: "Pincelada",
  thin: "Línea fina",
  none: "Sin subrayado",
};

/**
 * Rehace las opciones de un selector con las de la familia activa. Un valor
 * guardado fuera de la lista se conserva como «heredado» para no romper el
 * WYSIWYG de proyectos viejos.
 */
function setChoices(
  select: HTMLSelectElement,
  allowed: string[],
  labels: Record<string, string>,
): boolean {
  const current = select.value;
  const legacy = current !== "" && !allowed.includes(current);
  select.replaceChildren();
  for (const value of allowed) {
    const option = document.createElement("option");
    option.value = value;
    option.textContent = labels[value] ?? value;
    select.appendChild(option);
  }
  if (legacy) {
    const option = document.createElement("option");
    option.value = current;
    option.textContent = `${labels[current] ?? current} (heredado)`;
    select.appendChild(option);
  }
  if (current) select.value = current;
  return legacy;
}

/** Aviso discreto para un valor heredado que el render sigue respetando. */
function setLegacyNote(node: HTMLElement, value: string, labels: Record<string, string>, visible: boolean) {
  node.textContent = visible
    ? `«${labels[value] ?? value}» no pertenece a esta familia; se conserva para no cambiar el render. Restablecer esta familia lo corrige.`
    : "";
  node.classList.toggle("hidden", !visible);
}

/** Perfil inicial de una familia, derivado de los defaults de su manifiesto.
 * La fábrica de estilo/paleta/subrayado cuando el manifiesto no declara valor
 * es el primer ítem del menú de la familia (regla del contrato).
 */
function defaultTypeProfile(template: TemplateOption | undefined): TypeProfile {
  const menus = familyMenus(template ? familyOf(template) : "chicha");
  return {
    font: template?.default_font ?? "lilita_one",
    weight: template?.default_lyric_weight ?? "normal",
    size: template?.default_lyric_size ?? 1,
    color: template?.default_lyric_color ?? "auto",
    align: template?.default_lyric_align ?? "center",
    lines: template?.default_lyric_lines ?? 3,
    lyric_style: template?.default_lyric_style ?? menus.styles[0],
    palette: template?.default_palette ?? menus.palettes[0],
    underline: template?.default_underline ?? menus.underlines[0],
    backdrop_palette: template?.default_backdrop_palette ?? "auto",
    backdrop_color: "#1b0b33",
    backdrop_glow: "#7c3aed",
    backdrop_intensity: 0.6,
    backdrop_direction: "diagonal",
  };
}

function readTypeProfile(): TypeProfile {
  return {
    font: el.pFont.value,
    weight: el.pLyricWeight.value,
    size: Number(el.pLyricSize.value),
    color: el.pLyricColor.dataset.auto === "0" ? el.pLyricColor.value : "auto",
    align: el.pLyricAlign.value,
    lines: Number(el.pLyricLines.value),
    lyric_style: el.pStyle.value,
    palette: el.pPalette.value,
    underline: el.pUnderline.value,
    backdrop_palette: el.pBackdrop.value,
    backdrop_color: el.pBackdropColor.value,
    backdrop_glow: el.pBackdropGlow.value,
    backdrop_intensity: Number(el.pBackdropIntensity.value),
    backdrop_direction: el.pBackdropDirection.value,
  };
}

/** Aplica un perfil de familia a los controles.
 *
 * El bloque de fondo solo se aplica si la plantilla destino lo usa: el perfil
 * de Chicha o Editorial lo lleva guardado, pero restaurarlo no tendría efecto.
 */
function applyTypeProfile(profile: TypeProfile, template: TemplateOption | undefined) {
  populateFonts(profile.font);
  el.pFont.value = profile.font;
  populateWeights(profile.weight);
  el.pLyricWeight.value = profile.weight;
  el.pLyricSize.value = String(profile.size);
  setLyricColor(profile.color);
  el.pLyricAlign.value = profile.align;
  el.pLyricLines.value = String(profile.lines);
  if (profile.lyric_style) el.pStyle.value = profile.lyric_style;
  if (profile.palette) el.pPalette.value = profile.palette;
  if (profile.underline) el.pUnderline.value = profile.underline;
  if (template?.gradient || template?.panel_gradient) {
    if (profile.backdrop_palette) el.pBackdrop.value = profile.backdrop_palette;
    if (profile.backdrop_color) el.pBackdropColor.value = profile.backdrop_color;
    if (profile.backdrop_glow) el.pBackdropGlow.value = profile.backdrop_glow;
    if (profile.backdrop_intensity !== undefined) {
      el.pBackdropIntensity.value = String(profile.backdrop_intensity);
    }
    if (profile.backdrop_direction) el.pBackdropDirection.value = profile.backdrop_direction;
  }
}

/** Guarda en memoria el perfil de la familia activa antes de cambiar de plantilla. */
function captureActiveTypeProfile() {
  familyProfiles[activeFamily] = readTypeProfile();
}

type RangeReadout = {
  input: HTMLInputElement;
  number: HTMLInputElement;
  reset: HTMLButtonElement;
  tick: HTMLSpanElement;
  name: string;
};

/**
 * Añade a una barra de parámetro su valor editable y su restablecer.
 * Es el único componente de barra del inspector: nombre, número y botón
 * de fábrica se construyen igual para cualquier control, y el valor
 * escrito se ajusta a la rejilla del paso antes de guardarse.
 */
function enhanceRange(input: HTMLInputElement): RangeReadout {
  const label = input.closest("label");
  const head = document.createElement("span");
  head.className = "range-head";
  const name = document.createElement("span");
  name.className = "range-name";
  if (label) {
    while (label.firstChild && label.firstChild !== input) {
      name.appendChild(label.firstChild);
    }
  }
  const fieldName = name.textContent.trim();
  head.appendChild(name);

  const controls = document.createElement("span");
  controls.className = "range-controls";

  const number = document.createElement("input");
  number.type = "number";
  number.className = "range-number";
  number.min = input.min;
  number.max = input.max;
  number.step = input.step;
  number.title = "Valor actual. Escribe un valor y pulsa Enter.";
  number.addEventListener("keydown", (event) => {
    if (event.key === "Enter") number.blur();
  });
  number.addEventListener("change", () => {
    const snapped = snapRangeValue(
      Number(number.value),
      Number(input.min),
      Number(input.max),
      Number(input.step),
    );
    input.value = String(snapped);
    syncRangeReadouts();
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
  });
  controls.appendChild(number);

  const reset = document.createElement("button");
  reset.type = "button";
  reset.className = "range-reset";
  reset.textContent = "↺";
  reset.addEventListener("click", () => {
    input.value = String(rangeDefault(input));
    syncRangeReadouts();
    input.dispatchEvent(new Event("input", { bubbles: true }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
  });
  controls.appendChild(reset);
  head.appendChild(controls);

  const wrap = document.createElement("span");
  wrap.className = "range-wrap";
  if (label) {
    label.insertBefore(head, input);
    label.insertBefore(wrap, input);
  }
  wrap.appendChild(input);
  const tick = document.createElement("span");
  tick.className = "range-tick";
  tick.setAttribute("aria-hidden", "true");
  wrap.appendChild(tick);
  return { input, number, reset, tick, name: fieldName };
}

/**
 * Toda barra de parámetro de cualquier pestaña recibe el mismo trato.
 * Las de transporte (posición, volumen) viven fuera del inspector y
 * quedan fuera a propósito: no tienen valor de fábrica.
 */
const rangeReadouts = Array.from(
  document.querySelectorAll<HTMLInputElement>('.tabpanel input[type="range"]'),
).map(enhanceRange);

function activeTemplate(): TemplateOption | undefined {
  return templates.find((t) => t.id === el.pTemplate.value);
}

/** Valor de fábrica de una barra según la plantilla activa. */
function rangeDefault(input: HTMLInputElement): number {
  const template = activeTemplate();
  const profile = defaultTypeProfile(template);
  switch (input.id) {
    case "p-lyric-size":
      return profile.size;
    case "p-editorial-logo-scale":
    case "p-editorial-logo-x":
    case "p-editorial-logo-y": {
      const logo = logoResetValues({
        scale: template?.default_logo_scale ?? null,
        x: template?.default_logo_x ?? null,
        y: template?.default_logo_y ?? null,
      });
      if (input.id === "p-editorial-logo-scale") return logo.scale;
      if (input.id === "p-editorial-logo-x") return logo.x;
      return logo.y;
    }
    default:
      return Number(input.defaultValue) || 0;
  }
}

/**
 * Relleno visual de una barra: fija `--fill` (0–100 %) según su valor, para
 * que la pista CSS se pinte hasta el pulgar. Se llama en cada sitio donde
 * el código mueve un deslizador (parámetros, transporte, volumen).
 */
function setRangeFill(input: HTMLInputElement) {
  const min = Number(input.min);
  const max = Number(input.max);
  const pct = max > min ? ((Number(input.value) - min) / (max - min)) * 100 : 0;
  input.style.setProperty("--fill", `${Math.min(100, Math.max(0, pct))}%`);
}

/** Pinta en cada barra su valor actual y cuánto se alejó de la fábrica. */
function syncRangeReadouts() {
  for (const { input, number, reset, tick, name } of rangeReadouts) {
    const base = rangeDefault(input);
    const decimals = decimalsFromStep(input.step);
    const value = Number(input.value);
    const atDefault = isAtDefault(value, base, decimals);
    const current = formatRangeValue(value, decimals);
    const defaultValue = formatRangeValue(base, decimals);
    const delta = formatDelta(value, base, decimals);

    // El campo en edición no se pisa: lo que se teclea manda hasta el Enter.
    if (document.activeElement !== number) number.value = current;
    number.disabled = input.disabled;
    number.dataset.dirty = atDefault ? "false" : "true";
    number.title = `Ahora ${current} · por defecto ${defaultValue} (diferencia ${delta})`;
    number.setAttribute(
      "aria-label",
      `${name}: ${current}, diferencia ${delta} respecto a ${defaultValue}`,
    );

    reset.disabled = input.disabled;
    reset.dataset.atDefault = atDefault ? "true" : "false";
    reset.title = atDefault
      ? `Valor por defecto: ${defaultValue}`
      : `Restablecer al valor por defecto (${defaultValue})`;
    reset.setAttribute(
      "aria-label",
      `Restablecer ${name} al valor por defecto ${defaultValue}`,
    );
    input.title = `Ahora ${current} · por defecto ${defaultValue}`;

    const min = Number(input.min);
    const max = Number(input.max);
    const pct = max > min ? Math.round(((base - min) / (max - min)) * 1000) / 10 : 0;
    tick.style.left = `calc(8px + ${pct}% - ${(pct * 0.16).toFixed(2)}px)`;
    setRangeFill(input);
    tick.title = `Valor por defecto: ${defaultValue}`;
  }
}
syncRangeReadouts();

/* --- punto de cambios por pestaña ----------------------------------------- */

type PanelControl = HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement;

/** Selects cuyo valor de fábrica viene del manifiesto de la plantilla activa. */
const SELECT_DEFAULT_FIELDS: Partial<Record<string, keyof TemplateOption>> = {
  "p-ficha": "default_ficha",
  "p-font": "default_font",
  "p-style": "default_lyric_style",
  "p-palette": "default_palette",
  "p-underline": "default_underline",
  "p-highlight": "default_highlight",
  "p-backdrop": "default_backdrop_palette",
  "p-lyric-weight": "default_lyric_weight",
  "p-lyric-align": "default_lyric_align",
  "p-lyric-lines": "default_lyric_lines",
};

/** Textos cuyo valor de fábrica es el default de Rust, no el HTML vacío. */
const FIXED_TEXT_DEFAULTS: Record<string, string> = {
  "p-end-message": "Mira el video completo con letra en el canal",
  "p-end-cta": "Suscríbete para más",
};

/** Variación editorial activa: es la fábrica de sus tres colores. */
function editorialPaletteById(): EditorialPalette | null {
  const id = project?.params.editorial_palette;
  if (!id) return null;
  return editorialPalettes.find((p) => p.id === id) ?? null;
}

/** Valor de fábrica de un control; null = no rastreado. */
function controlDefault(c: PanelControl): string | null {
  // El color de letra de fábrica es «auto»: mientras esté en automático el
  // selector no cuenta; en manual cualquier color difiere de la fábrica.
  if (c.id === "p-lyric-color") {
    return (c as HTMLInputElement).dataset.auto === "1"
      ? c.value.toLowerCase()
      : "auto";
  }
  const fixedText = FIXED_TEXT_DEFAULTS[c.id];
  if (fixedText !== undefined) return fixedText;
  if (c instanceof HTMLSelectElement) {
    // Fábricas fijas: no dependen de la plantilla ni del proyecto.
    if (c.id === "p-fps") return "60";
    if (c.id === "p-backdrop-direction") return "diagonal";
    if (c.id === "p-end-transition") return "fade";
    const field = SELECT_DEFAULT_FIELDS[c.id];
    if (!field) return null;
    const value = activeTemplate()?.[field];
    if (value !== null && value !== undefined) return String(value);
    // Sin default en el manifiesto: la fábrica es el primer ítem del menú de
    // la familia (p. ej. T2 o T3 sin estilo/paleta/subrayado declarados).
    // Coincide con los tres fallbacks que antes vivían aquí a mano. p-ficha
    // sin región queda deshabilitada y oculta en syncFormatUi.
    const family = familyOf(activeTemplate());
    if (c.id === "p-style") return familyMenus(family).styles[0] ?? null;
    if (c.id === "p-palette") return familyMenus(family).palettes[0] ?? null;
    if (c.id === "p-underline") return familyMenus(family).underlines[0] ?? null;
    return null;
  }
  if (c instanceof HTMLInputElement) {
    if (c.type === "range") return String(rangeDefault(c));
    if (c.type === "checkbox") {
      // Este control es «mostrar artista» en Editorial/Discografía (fábrica
      // false en las variantes glossy como Discografía) y «texto sobre la
      // foto» en el resto (fábrica false en Rust).
      if (c.id === "p-editorial-artist") {
        const t = activeTemplate();
        return t?.editorial && !t.glossy ? "checked" : "unchecked";
      }
      return c.defaultChecked ? "checked" : "unchecked";
    }
    if (c.type === "color") {
      const palette = editorialPaletteById();
      if (c.id === "p-editorial-bg" && palette) return palette.background.toLowerCase();
      if (c.id === "p-editorial-support" && palette) return palette.support.toLowerCase();
      if (c.id === "p-editorial-accent" && palette) return palette.accent.toLowerCase();
      return c.defaultValue.trim().toLowerCase();
    }
    return c.defaultValue.trim();
  }
  return c.defaultValue.trim();
}

/** Comparación con tolerancia al paso en las barras y a las mayúsculas en colores. */
function controlEquals(c: PanelControl, def: string): boolean {
  if (c instanceof HTMLInputElement && c.type === "range") {
    return isAtDefault(Number(c.value), Number(def), decimalsFromStep(c.step));
  }
  if (c instanceof HTMLInputElement && c.type === "checkbox") {
    return (c.checked ? "checked" : "unchecked") === def;
  }
  if (c instanceof HTMLInputElement && c.type === "color") {
    return c.value.toLowerCase() === def;
  }
  return c.value.trim() === def;
}

/** Cambios de medios: la fábrica es la portada del audio. Una imagen propia
 * (o quitarla), una insignia o un logo propio encienden el punto de Diseño
 * solo si su grupo está visible en la plantilla activa.
 */
function panelMediaDirty(tab: TabName): boolean {
  if (tab !== "diseno" || !project) return false;
  const params = project.params;
  const visible = (e: HTMLElement) => !e.classList.contains("hidden");
  if (visible(el.artworkGroup) && (!!params.artwork_path || params.artwork_none)) {
    return true;
  }
  if (visible(el.editorialMedia) && !!params.badge_path) return true;
  return visible(el.editorialLogo) && !!params.editorial_logo_path;
}

/** Pinta el punto ● de cada pestaña cuando algún control aplicable difiere de fábrica.
 *
 * Un control deshabilitado o dentro de un subgrupo oculto no tiene efecto en la
 * plantilla activa y no enciende el punto; la pestaña inactiva no cuenta como
 * subgrupo oculto porque su contenido sigue siendo el del usuario.
 */
function syncTabDots() {
  for (const tab of TAB_NAMES) {
    const controls = tabPanels[tab].querySelectorAll<PanelControl>("input, select, textarea");
    let dirty = false;
    for (const c of controls) {
      // El número de una barra es el espejo de su deslizador: cuenta una vez.
      if (c.classList.contains("range-number")) continue;
      if (c.disabled || c.closest(".hidden:not(.tabpanel)")) continue;
      const def = controlDefault(c);
      if (def === null || controlEquals(c, def)) continue;
      dirty = true;
      break;
    }
    if (!dirty) dirty = panelMediaDirty(tab);
    tabButtons[tab].dataset.dirty = dirty ? "true" : "false";
  }
}

const kb = (bytes: number) =>
  bytes > 1_048_576
    ? `${(bytes / 1_048_576).toFixed(1)} MB`
    : `${Math.round(bytes / 1024)} KB`;

function setStatus(text: string, kind: "info" | "error" | "ok" = "info") {
  el.status.textContent = text;
  el.status.dataset.kind = kind;
}

function updateExportEnabled() {
  el.export.disabled =
    mode === "rockola" ||
    !project ||
    !project.has_lyrics ||
    project.synced === 0 ||
    !ffmpegOk;
}

/**
 * Refleja el modo activo en pestañas y acciones: en rockola las pestañas de
 * canción no se pueden usar y sus botones quedan deshabilitados; en canción
 * todo depende de que haya un proyecto abierto y no se esté exportando.
 */
function syncModeControls() {
  const rockolaMode = mode === "rockola";
  const songReady = !rockolaMode && project !== null;
  for (const tab of TAB_NAMES) {
    tabButtons[tab].disabled = rockolaMode && tab !== "rockola";
  }
  el.reset.disabled = !songReady || exporting;
  el.lyricsOpen.disabled = !songReady || exporting;
  el.fromNow.disabled = !songReady;
  el.toNow.disabled = !songReady;
  if (!songReady) el.export.disabled = true;
  else updateExportEnabled();
}

function readPreviewQuality(): PreviewQuality {
  try {
    return parsePreviewQuality(localStorage.getItem(PREVIEW_QUALITY_KEY));
  } catch {
    return "auto";
  }
}

let previewQuality: PreviewQuality = readPreviewQuality();

/** Ancho nativo del formato activo, el mismo del MP4. */
function nativePreviewWidth(): number {
  return el.pFormat.value === "vertical" ? 1080 : 1920;
}

/** Ancho real de la previsualización en píxeles. */
function previewWidth(): number {
  return previewWidthFor({
    quality: previewQuality,
    playing,
    nativeWidth: nativePreviewWidth(),
    viewportWidth: el.frame.clientWidth,
    dpr: window.devicePixelRatio || 1,
  });
}

function syncPreviewQualityNote() {
  const format = el.pFormat.value === "vertical" ? "vertical" : "landscape";
  el.previewQualityNote.textContent = previewQualityNote(previewQuality, format);
}

el.pPreviewQuality.value = previewQuality;
syncPreviewQualityNote();

let previewContext: CanvasRenderingContext2D | null = null;

function previewCtx(): CanvasRenderingContext2D | null {
  previewContext ??= el.preview.getContext("2d");
  return previewContext;
}

/**
 * Pinta un fotograma RGBA crudo (`[ancho u32 LE][alto u32 LE][píxeles]`) en
 * el canvas de preview. Sin PNG: ni encode en el backend ni decode aquí.
 */
function showPreviewBytes(bytes: ArrayBuffer) {
  const data =
    bytes instanceof ArrayBuffer
      ? bytes
      : new Uint8Array(bytes as unknown as number[]).buffer;
  if (data.byteLength < 8) return;
  const view = new DataView(data);
  const width = view.getUint32(0, true);
  const height = view.getUint32(4, true);
  if (width === 0 || height === 0 || data.byteLength !== 8 + width * height * 4) {
    return;
  }
  const ctx = previewCtx();
  if (!ctx) return;
  if (el.preview.width !== width || el.preview.height !== height) {
    el.preview.width = width;
    el.preview.height = height;
  }
  ctx.putImageData(
    new ImageData(new Uint8ClampedArray(data, 8, width * height * 4), width, height),
    0,
    0,
  );
  fitPreviewCanvas();
  positionEndOverlay();
  el.empty.classList.add("hidden");
}

/** Ajusta el canvas al marco con `contain` (el elemento ES la imagen). */
function fitPreviewCanvas() {
  const cw = el.preview.width;
  const ch = el.preview.height;
  if (!cw || !ch) return;
  const availW = el.frame.clientWidth;
  const availH = el.frame.clientHeight;
  if (!availW || !availH) return;
  const scale = Math.min(availW / cw, availH / ch);
  el.preview.style.width = `${Math.max(1, Math.floor(cw * scale))}px`;
  el.preview.style.height = `${Math.max(1, Math.floor(ch * scale))}px`;
}

/** Área real que ocupa la imagen dentro del marco: el canvas ya viene ajustado. */
function previewContentRect(): {
  left: number;
  top: number;
  width: number;
  height: number;
} {
  const box = el.preview.getBoundingClientRect();
  return { left: box.left, top: box.top, width: box.width, height: box.height };
}

/** Ajusta el contenedor de videos al área real de la imagen de preview. */
function positionEndOverlay() {
  const img = previewContentRect();
  const frame = el.frame.getBoundingClientRect();
  if (img.width === 0 || img.height === 0) {
    el.endOverlay.classList.add("hidden");
    return;
  }
  el.endOverlay.style.left = `${img.left - frame.left}px`;
  el.endOverlay.style.top = `${img.top - frame.top}px`;
  el.endOverlay.style.width = `${img.width}px`;
  el.endOverlay.style.height = `${img.height}px`;
}

function syncOverlayVideo(
  video: HTMLVideoElement,
  show: boolean,
  relative: number,
  holdAt?: number,
  mediaStart = 0,
) {
  video.classList.toggle("hidden", !show);
  if (!show) {
    video.pause();
    return;
  }
  if (video.readyState < 1) return;
  const end = holdAt ?? Math.max(0, (video.duration || 0) - 0.04);
  const target = mediaStart + relative;
  if (target >= end) {
    video.pause();
    if (Math.abs(video.currentTime - end) > 0.05) video.currentTime = end;
    return;
  }
  if (playing) {
    if (Math.abs(video.currentTime - target) > 0.3) video.currentTime = target;
    if (video.paused) void video.play().catch(() => {});
  } else {
    video.pause();
    if (Math.abs(video.currentTime - target) > 0.05) video.currentTime = target;
  }
}

/** Muestra el video del cierre cuando el cabezal entra en su ventana. */
function syncEndScreenPreview(tMs: number) {
  const params = project?.params;
  if (!params || (subscribeUrl === null && tiktokUrl === null)) {
    if (!el.endOverlay.classList.contains("hidden")) {
      el.endOverlay.classList.add("hidden");
      syncOverlayVideo(el.endTiktokVideo, false, 0);
      syncOverlayVideo(el.endSubscribeVideo, false, 0);
    }
    return;
  }
  positionEndOverlay();
  const vertical = el.pFormat.value === "vertical";
  const tiktok = vertical && params.tiktok_end_screen_enabled;
  const youtube = params.end_screen_enabled && !tiktok;
  const duration = Math.max(
    0,
    (tiktok ? params.tiktok_end_screen_duration : params.end_screen_duration) * 1000,
  );
  const toMs = clipEndMs();
  const start = vertical ? toMs + 1000 : toMs - duration;
  const active = duration > 0 && tMs >= start && tMs < start + duration;
  const relative = (tMs - start) / 1000;

  const showTiktok = active && tiktok && tiktokUrl !== null;
  const showSubscribe =
    active && youtube && params.end_screen_show_subscribe_video && subscribeUrl !== null;
  const subDelay = params.end_screen_transition === "fade" && duration >= 3800 ? 0.4 : 0;
  const subRel = relative - subDelay;
  const subDuration = 3.34;
  const subActive = showSubscribe && subRel >= 0 && subRel < subDuration;
  el.endOverlay.classList.toggle("hidden", !showTiktok && !subActive);
  el.endTiktokVideo.classList.toggle("hidden", !showTiktok);
  el.endSubscribeWrap.classList.toggle("hidden", !subActive);

  if (showTiktok) {
    if (el.endTiktokVideo.dataset.src !== tiktokUrl) {
      el.endTiktokVideo.src = tiktokUrl!;
      el.endTiktokVideo.dataset.src = tiktokUrl!;
    }
    syncOverlayVideo(el.endTiktokVideo, true, relative);
  } else {
    syncOverlayVideo(el.endTiktokVideo, false, relative);
  }

  if (showSubscribe) {
    if (el.endSubscribeVideo.dataset.src !== subscribeUrl) {
      el.endSubscribeVideo.src = subscribeUrl!;
      el.endSubscribeVideo.dataset.src = subscribeUrl!;
    }
    const box = el.endOverlay.getBoundingClientRect();
    const cardW = (vertical ? 0.80 : 0.44) * box.width;
    const cardH = (cardW * 240) / 1040;
    const x = (box.width - cardW) / 2;
    const y = vertical ? box.height * 0.76 : box.height * 0.65;
    el.endSubscribeWrap.style.left = `${x}px`;
    el.endSubscribeWrap.style.top = `${y}px`;
    el.endSubscribeWrap.style.width = `${cardW}px`;
    el.endSubscribeWrap.style.height = `${cardH}px`;
    const scale = cardW / 1040;
    el.endSubscribeVideo.style.width = `${1920 * scale}px`;
    el.endSubscribeVideo.style.height = `${1080 * scale}px`;
    el.endSubscribeVideo.style.left = `${-440 * scale}px`;
    el.endSubscribeVideo.style.top = `${-790 * scale}px`;
    syncOverlayVideo(el.endSubscribeVideo, subActive, Math.max(0, subRel), subDuration, 0);
  } else {
    syncOverlayVideo(el.endSubscribeVideo, false, relative);
  }
}

// Sin listener de `load`: el canvas se ajusta al pintar cada fotograma
// (`fitPreviewCanvas` en `showPreviewBytes`).

/** Pide el fotograma del cabezal. Si `force` es true y hay uno en vuelo, encola el último. */
async function requestFrame(t: number, force = false) {
  syncEndScreenPreview(t);
  if (!rockola && !project) return;
  if (inFlight) {
    if (force) pendingFrame = t;
    return;
  }
  inFlight = true;
  const token = ++frameRequest;
  try {
    // Llegan píxeles RGBA crudos, no una URL base64: menos peso por fotograma.
    const endMs = clipEndMs();
    const bytes = rockola
      ? await invoke<ArrayBuffer>("rockola_preview_frame", {
          tMs: Math.round(t),
          width: previewWidth(),
        })
      : await invoke<ArrayBuffer>("preview_frame", {
          tMs: Math.round(t),
          width: previewWidth(),
          endMs,
        });
    if (token === frameRequest) showPreviewBytes(bytes);
  } catch (e) {
    setStatus(`No se pudo previsualizar: ${e}`, "error");
  } finally {
    inFlight = false;
    if (pendingFrame !== null) {
      const next = pendingFrame;
      pendingFrame = null;
      void requestFrame(next);
    }
  }
}

let wordmarkPreviewToken = 0;
let wordmarkPreviewAt = 0;

/** Pide un fotograma con el logo en una posición provisional (sin guardar). */
async function requestWordmarkFrame(x: number, y: number) {
  if (!adjustingLogo || !project) return;
  const now = performance.now();
  if (now - wordmarkPreviewAt < 70) return;
  wordmarkPreviewAt = now;
  const token = ++wordmarkPreviewToken;
  try {
    const bytes = await invoke<ArrayBuffer>("preview_wordmark", {
      x,
      y,
      tMs: Number(el.scrub.value),
    });
    if (token === wordmarkPreviewToken) showPreviewBytes(bytes);
  } catch {
    // El ajuste final avisa si hay un error real.
  }
}

function populateTemplates(format: string, selectedId?: string | null) {
  const list = templates.filter(
    (t) => t.format === format && (!t.hidden || t.id === selectedId),
  );
  if (list.length === 0) return;

  el.pTemplate.replaceChildren();
  // Los grupos llegan de los datos: agregar una familia no toca este código.
  const groups: { key: FamilyKey; label: string }[] = families.map((f) => ({
    key: f.id,
    label: f.label,
  }));
  if (groups.length === 0) {
    // Sin catálogo de familias (arranque degradado) la lista queda plana.
    for (const t of list) {
      const opt = document.createElement("option");
      opt.value = t.id;
      opt.textContent = t.name;
      opt.disabled = t.hidden;
      el.pTemplate.appendChild(opt);
    }
  }
  for (const group of groups) {
    const items = list.filter((t) => familyOf(t) === group.key);
    if (items.length === 0) continue;
    const optgroup = document.createElement("optgroup");
    optgroup.label = group.label;
    for (const t of items) {
      const opt = document.createElement("option");
      opt.value = t.id;
      opt.textContent = t.name;
      opt.disabled = t.hidden;
      optgroup.appendChild(opt);
    }
    el.pTemplate.appendChild(optgroup);
  }

  const valid = selectedId && list.some((t) => t.id === selectedId) ? selectedId : list[0].id;
  el.pTemplate.value = valid;
}

function syncFormatUi() {
  const format = el.pFormat.value;
  const current = templates.find((t) => t.id === el.pTemplate.value);
  if (current && current.format !== format) {
    populateTemplates(format, current.counterpart);
  } else if (el.pTemplate.options.length <= 1 && templates.length > 0) {
    populateTemplates(format, el.pTemplate.value);
  }
  const active = templates.find((t) => t.id === el.pTemplate.value);
  const family = familyOf(active);
  const info = familyInfo(family);
  const gradient = !!active?.gradient;
  const panelGradient = !!active?.panel_gradient;
  const showGradient = gradient || panelGradient;
  const editorial = !!active?.editorial;
  const glossy = !!active?.glossy;
  const lyricFamily = gradient || editorial;
  const hasArtwork = !!active?.has_artwork;
  const hasArtworkFit = !!active?.has_artwork_fit;
  const hasLogo = !!active?.has_logo;

  // Identidad: la familia se entiende sin leer el nombre del diseño.
  el.familyBadge.textContent = info.label;
  el.familyDesc.textContent = info.desc;
  const other = format === "vertical" ? "16:9" : "9:16";
  const otherVersion = format === "vertical" ? "horizontal" : "vertical";
  el.formatNote.textContent =
    `Al cambiar a ${other} se usa la versión ${otherVersion} y se conserva su ` +
    "composición. La canción, la letra y las imágenes elegidas se comparten.";

  // Canción: nivel de ficha y nombre del artista viven junto a los metadatos.
  el.fichaField.classList.toggle("hidden", !active?.has_ficha);
  el.pFicha.disabled = active ? !active.has_ficha : format === "vertical";
  el.editorialArtistField.classList.toggle("hidden", !hasArtwork);
  el.trackSection.classList.remove("hidden");

  // Imagen: portada solo si la plantilla la usa; insignia y disco en Editorial.
  el.artworkGroup.classList.toggle("hidden", !hasArtwork);
  el.artworkFitField.classList.toggle("hidden", !hasArtworkFit);
  el.pArtworkFit.disabled = !hasArtworkFit;
  el.editorialMedia.classList.toggle("hidden", !editorial || !active?.has_cover);
  el.imageNote.classList.toggle("hidden", hasArtwork || editorial || hasLogo);
  el.imageSection.classList.toggle("hidden", !hasArtwork && !editorial && !hasLogo);
  el.logoAdjust.classList.toggle("hidden", !hasLogo);

  // Letra: un solo nombre para la tipografía en todas las familias; el
  // alcance (solo la letra o toda la familia) lo explica la nota del dato.
  el.fontNote.textContent = info.fontNote;
  el.typeNote.classList.toggle("hidden", lyricFamily);
  const allowedFonts = active && active.fonts.length > 0 ? active.fonts : null;
  const fontValue = el.pFont.value;
  const fontLegacy = !!allowedFonts && !!fontValue && !allowedFonts.includes(fontValue);
  el.typeLegacy.textContent = fontLegacy
    ? `«${fontLabel(fontValue)}» no pertenece a esta familia; se conserva como heredada para no cambiar el render. Restablecer esta familia la corrige.`
    : "";
  el.typeLegacy.classList.toggle("hidden", !fontLegacy);

  // Color y fondo: Gradiente lo usa de fondo completo; Retrato, en su panel.
  // Los colores solo se activan en modo manual: en automático o con un
  // preset el motor los ignora, y la interfaz lo muestra desactivándolos.
  el.backdropControls.classList.toggle("hidden", !showGradient);
  el.pBackdrop.disabled = !showGradient;
  el.pBackdropDirection.disabled = !showGradient;
  el.pBackdropIntensity.disabled = !showGradient;
  const backdropManual = el.pBackdrop.value === "manual";
  el.pBackdropColor.disabled = !showGradient || !backdropManual;
  el.pBackdropGlow.disabled = !showGradient || !backdropManual;

  // Color y fondo: un solo sistema por familia, leído de sus menús. Los tres
  // menús vacíos = la familia no usa el sistema de color de letra.
  const menus = familyMenus(family);
  const sinSistema =
    menus.styles.length === 0 &&
    menus.palettes.length === 0 &&
    menus.underlines.length === 0;
  el.lyricColorControls.classList.toggle("hidden", sinSistema);
  if (!sinSistema) {
    const styleLegacy = setChoices(el.pStyle, menus.styles, STYLE_LABELS);
    const paletteLegacy = setChoices(el.pPalette, menus.palettes, PALETTE_LABELS);
    const underlineLegacy = setChoices(
      el.pUnderline,
      menus.underlines,
      UNDERLINE_LABELS,
    );
    // Cada campo se muestra solo si su familia ofrece ese menú.
    el.styleField.classList.toggle("hidden", menus.styles.length === 0);
    el.paletteField.classList.toggle("hidden", menus.palettes.length === 0);
    el.underlineField.classList.toggle("hidden", menus.underlines.length === 0);
    setLegacyNote(el.styleLegacy, el.pStyle.value, STYLE_LABELS, styleLegacy);
    setLegacyNote(el.paletteLegacy, el.pPalette.value, PALETTE_LABELS, paletteLegacy);
    setLegacyNote(el.underlineLegacy, el.pUnderline.value, UNDERLINE_LABELS, underlineLegacy);
  } else {
    for (const note of [el.styleLegacy, el.paletteLegacy, el.underlineLegacy]) {
      note.textContent = "";
      note.classList.add("hidden");
    }
  }
  // El botón automático habla del sistema de color del motor: en Editorial el
  // auto es el acento, no la paleta.
  el.lyricColorAuto.textContent = editorial ? "Usar el acento" : "Usar la paleta";

  // La tipografía a medida es de las familias Gradiente y Editorial: en las
  // demás plantillas el motor conserva su composición. Lo que no aplica se
  // oculta (mismo criterio que el color por familia): los valores quedan
  // guardados y reaparecen al volver a una familia que sí los usa. El color
  // manual vive junto al resto del color de la letra, en Diseño.
  el.lyricTypeControls.classList.toggle("hidden", !lyricFamily);
  el.lyricManualColor.classList.toggle("hidden", !lyricFamily);
  el.pLyricSize.disabled = !lyricFamily;
  el.pLyricWeight.disabled = !lyricFamily;
  el.pLyricColor.disabled = !lyricFamily;
  el.lyricColorAuto.disabled = !lyricFamily || el.pLyricColor.dataset.auto !== "0";
  el.pLyricAlign.disabled = !lyricFamily;
  el.pLyricLines.disabled = !lyricFamily;
  const thirdLine = el.pLyricLines.querySelector<HTMLOptionElement>('option[value="3"]');
  if (thirdLine) {
    thirdLine.textContent = glossy ? "Todas las líneas" : "Anterior, activa y siguiente";
  }
  el.resetFamilyType.classList.toggle("hidden", !lyricFamily);

  syncEditorialUi();
  const vertical = format === "vertical";
  el.clipFields.classList.toggle("hidden", !vertical);
  el.fromNow.classList.toggle("hidden", !vertical);
  el.fromNow.disabled = !project;
  el.toNow.classList.toggle("hidden", !vertical);
  el.toNow.disabled = !project;
  syncEndScreenUi();
  syncEndScreenPreview(currentTimeMs());
  syncArtworkUi(false);
  syncTabDots();
  syncPreviewQualityNote();
}

/** Punto focal y zoom del formato visible.
 *
 * Horizontal y vertical son independientes: acercar el rostro en 9:16 no
 * mueve la foto del 16:9. Los proyectos viejos caen al valor legado.
 */
function currentFraming() {
  const fallback = { x: 0.5, y: 0.5, zoom: 1 };
  if (!project) return fallback;
  const p = project.params;
  if (el.pFormat.value === "vertical") {
    return { x: p.artwork_focus_x, y: p.artwork_focus_y, zoom: p.artwork_zoom };
  }
  return {
    x: p.artwork_h_focus_x ?? p.artwork_focus_x,
    y: p.artwork_h_focus_y ?? p.artwork_focus_y,
    zoom: p.artwork_h_zoom ?? p.artwork_zoom,
  };
}

function syncArtworkUi(syncValues = true) {
  const hidden = !!project?.params.artwork_none;
  const custom = !hidden && !!(project?.params.artwork_path);
  const embedded = !hidden && !!project?.has_audio_cover;
  el.artworkStatus.textContent = hidden
    ? "Sin portada."
    : custom
      ? "Imagen personalizada."
      : embedded
        ? "Portada del audio."
        : "Sin portada; elige una imagen.";
  el.resetArtwork.disabled = !custom && !hidden;
  el.clearArtwork.disabled = hidden || (!custom && !embedded);
  const active = templates.find((t) => t.id === el.pTemplate.value);
  const supportsFraming = !!active?.framing || el.pFormat.value === "vertical";
  el.artworkFraming.classList.toggle("hidden", !supportsFraming);
  if (syncValues) {
    const framing = currentFraming();
    el.pArtworkX.value = String(framing.x);
    el.pArtworkY.value = String(framing.y);
    el.pArtworkZoom.value = String(framing.zoom);
  }
  syncRangeReadouts();
}

function updateTime(t: number) {
  el.time.textContent = mmss(t);
  el.lyricsTime.textContent = mmssPrecise(t);
  el.scrub.value = String(Math.round(t));
  setRangeFill(el.scrub);
  if (!lyricsScrubbing) {
    el.lyricsScrub.value = String(Math.round(t));
    setRangeFill(el.lyricsScrub);
  }
  audio.volume = effectiveVolume(t);
}

function scheduleSave(delay = 400) {
  if (!project) return;
  syncFormatUi();
  if (saving !== null) window.clearTimeout(saving);
  saving = window.setTimeout(() => {
    saving = null;
    void saveNow();
  }, delay);
}

/**
 * Cadena de guardado serializada (el mismo patrón que ya usa la letra):
 * los guardados nunca se solapan, así un `apply_params` lento no puede ser
 * pisado por uno más nuevo ni revertir `project.*` al resolverse fuera de
 * orden. Llamadas mientras uno espera en cola lo comparten; las que llegan
 * con uno en vuelo encolan una pasada que captura el estado más reciente.
 */
let saveChain: Promise<void> = Promise.resolve();
let queuedSave: Promise<boolean> | null = null;
let saveInFlight = false;

/** Guarda el proyecto ya mismo (encolado tras cualquier guardado en vuelo). */
function saveNow(): Promise<boolean> {
  if (queuedSave) return queuedSave;
  const task: Promise<boolean> = saveChain.then(async () => {
    queuedSave = null;
    saveInFlight = true;
    try {
      return await doSaveNow();
    } catch {
      return false;
    } finally {
      saveInFlight = false;
    }
  });
  queuedSave = task;
  saveChain = task.then(
    () => undefined,
    () => undefined,
  );
  return task;
}

/** Ejecuta una escritura. Devuelve si salió bien. */
async function doSaveNow(): Promise<boolean> {
  const target = project;
  if (!target) return false;
  const params: Params = currentParams();
  const meta = readMeta();
  const fps = Number(el.pFps.value);
  const formatProfiles = captureFormatProfiles(params, fps);
  try {
    const result = await invoke<ApplyResult>("apply_params", {
      params,
      meta,
      fps,
      formatProfiles,
    });
    // Otra canción o la rockola reemplazó el proyecto mientras se guardaba:
    // el resultado viejo no debe pisar la ventana actual.
    if (project !== target) return false;
    // Se adopta lo normalizado por el backend (rutas inválidas limpiadas,
    // perfiles al día): la ventana y el sidecar cuentan lo mismo.
    project.params = result.params;
    project.meta = meta;
    project.fps = fps;
    project.format_profiles = result.format_profiles;
    project.wordmark = result.wordmark;
    if (adjustingLogo) placeHandle();
    await requestFrame(Number(el.scrub.value), true);
    if (result.warnings.length > 0) {
      setStatus(`Guardado con avisos: ${result.warnings.join("; ")}`, "info");
    } else {
      setStatus("Guardado.", "ok");
    }
    return true;
  } catch (e) {
    setStatus(`Error al guardar: ${e}`, "error");
    return false;
  }
}

/**
 * Espera a que no quede nada pendiente: el debounce, un guardado en cola o
 * uno en vuelo. Si durante la espera hubo cambios nuevos, repite hasta
 * dejar el estado estable. Lo usan exportar y el cierre de ventana.
 */
async function flushSave(): Promise<boolean> {
  let ok = true;
  while (saving !== null || queuedSave !== null || saveInFlight) {
    if (saving !== null) {
      window.clearTimeout(saving);
      saving = null;
    }
    ok = await saveNow();
  }
  return ok;
}

function readMeta(): Meta {
  const parseYear = (v: string) => {
    const trimmed = v.trim();
    if (trimmed === "") return null;
    const n = Number(trimmed);
    return Number.isInteger(n) && n >= 1900 && n <= 2100 ? n : null;
  };
  return {
    title: el.mTitle.value.trim() || null,
    artist: el.mArtist.value.trim() || null,
    album: el.mAlbum.value.trim() || null,
    year: parseYear(el.mYear.value),
    label: el.mLabel.value.trim() || null,
    catalog: project?.meta.catalog ?? null,
    bpm: project?.meta.bpm ?? null,
  };
}

function fillMeta(meta: Meta) {
  el.mTitle.value = meta.title ?? "";
  el.mArtist.value = meta.artist ?? "";
  el.mAlbum.value = meta.album ?? "";
  el.mYear.value = meta.year ? String(meta.year) : "";
  el.mLabel.value = meta.label ?? "";
}

/** Vuelca un proyecto completo en los controles de la ventana. */
function fillParams(params: Params, fps: number) {
  el.pFicha.value = params.ficha;
  el.pFormat.value = params.format;
  const defaultId = params.format === "vertical" ? "T3" : "T1_POLAROID";
  populateTemplates(params.format, params.template ?? defaultId);
  familyProfiles = { ...(params.family_profiles ?? {}) };
  const active = templates.find((t) => t.id === el.pTemplate.value);
  activeFamily = familyOf(active);
  const profile =
    familyProfiles[activeFamily] ?? {
      font: params.font,
      weight: params.lyric_weight,
      size: params.lyric_size,
      color: params.lyric_color,
      align: params.lyric_align,
      lines: params.lyric_lines,
    };
  // Campos de aspecto del perfil: si el sidecar no los trae, se siembran desde
  // params — el snapshot por formato manda al abrir y al cambiar de formato.
  profile.lyric_style ??= params.lyric_style;
  profile.palette ??= params.palette;
  profile.underline ??= params.underline;
  profile.backdrop_palette ??= params.backdrop_palette;
  profile.backdrop_color ??= params.backdrop_color;
  profile.backdrop_glow ??= params.backdrop_glow;
  profile.backdrop_intensity ??= params.backdrop_intensity;
  profile.backdrop_direction ??= params.backdrop_direction;
  familyProfiles[activeFamily] = profile;
  applyTypeProfile(profile, active);
  el.pStyle.value = params.lyric_style;
  el.pHighlight.value = params.highlight;
  el.pPalette.value = params.palette;
  el.pBackdrop.value = params.backdrop_palette;
  el.pBackdropColor.value = hexOr(params.backdrop_color, "#1b0b33");
  el.pBackdropGlow.value = hexOr(params.backdrop_glow, "#7c3aed");
  el.pBackdropIntensity.value = String(params.backdrop_intensity);
  el.pBackdropDirection.value = params.backdrop_direction;
  el.pUnderline.value = params.underline;
  el.pArtworkFit.value = params.artwork_fit ?? "cover";
  const normalized: Record<string, MetaOverride> = {};
  for (const [field, value] of Object.entries(params.meta_overrides ?? {})) {
    if (value.color !== null) normalized[field] = { color: value.color };
  }
  metaOverrides = normalized;
  syncMetaAdjust();
  el.pFps.value = String(fps);
  const durationS = (project?.duration_ms ?? 0) / 1000;
  el.from.value = (params.clip_from ?? 0).toFixed(1);
  el.to.value = (params.clip_to ?? durationS).toFixed(1);
  fillEditorial(params);
  fillEndScreen(params);
  syncBadgeUi();
  syncFormatUi();
  syncArtworkUi();
}

let editorialChoice = "referencia";

function editorialPreset(id: string): EditorialPalette | undefined {
  return editorialPalettes.find((preset) => preset.id === id);
}

function fillEditorial(params: Params) {
  editorialChoice = params.editorial_palette;
  const preset = editorialPreset(editorialChoice);
  el.pEditorialBg.value = preset
    ? preset.background
    : hexOr(params.editorial_bg, "#e9713d");
  el.pEditorialSupport.value = preset
    ? preset.support
    : hexOr(params.editorial_support, "#f6f6f6");
  el.pEditorialAccent.value = preset
    ? preset.accent
    : hexOr(params.editorial_accent, "#101010");
  const editorial = !!activeTemplate()?.editorial;
  el.pEditorialArtist.checked = editorial
    ? params.editorial_show_artist
    : params.photo_text_enabled;
  el.pEditorialPhoto.value = params.editorial_photo_text;
  el.pPhotoTextX.value = String(params.photo_text_offset_x);
  el.pPhotoTextY.value = String(params.photo_text_offset_y);
  el.pEditorialCover.checked = params.editorial_show_cover;
  el.pEditorialScale.value = String(params.editorial_cover_scale);
  el.pEditorialCoverX.value = String(params.editorial_cover_x);
  el.pEditorialCoverY.value = String(params.editorial_cover_y);
  el.pEditorialLogo.checked = params.editorial_show_logo;
  const logo = activeTemplate();
  // Sin ajuste propio, los sliders muestran la fábrica del manifiesto. Un
  // proyecto viejo trae los `editorial_logo_*` anteriores y no debe mover el
  // logo al abrirse.
  const logoValues = logoSliderValues(
    {
      scale: params.editorial_logo_scale,
      x: params.editorial_logo_x,
      y: params.editorial_logo_y,
    },
    {
      scale: logo?.default_logo_scale ?? null,
      x: logo?.default_logo_x ?? null,
      y: logo?.default_logo_y ?? null,
    },
    {
      customized: params.logo_customized,
      hasCustomPath: !!params.editorial_logo_path,
      hasWordmark: !!logo?.has_wordmark,
    },
  );
  el.pEditorialLogoScale.value = String(logoValues.scale);
  el.pEditorialLogoX.value = String(logoValues.x);
  el.pEditorialLogoY.value = String(logoValues.y);
  el.pEditorialLyricOffset.value = String(params.editorial_lyric_offset);
  el.pEditorialTitleScale.value = String(params.editorial_title_scale);
  el.pEditorialArtistScale.value = String(params.editorial_artist_scale);
  el.pEditorialTimelineScale.value = String(params.editorial_timeline_scale);
  el.pMetaGroupX.value = String(params.meta_group_x);
  el.pMetaGroupY.value = String(params.meta_group_y);
  el.pMetaGroupScale.value = String(params.meta_group_scale ?? 1);
  fillMetaScales(params);
  syncLogoUi();
  renderEditorialPalettes();
}

function readMetaScales(): [number, number, number] {
  return [
    Number(el.pMetaAlbum.value),
    Number(el.pMetaLabel.value),
    Number(el.pMetaYear.value),
  ];
}

function writeMetaScales(scales: [number, number, number]) {
  el.pMetaAlbum.value = String(scales[0]);
  el.pMetaLabel.value = String(scales[1]);
  el.pMetaYear.value = String(scales[2]);
  syncRangeReadouts();
}

function fillMetaScales(params: Params) {
  writeMetaScales(
    params.format === "vertical"
      ? [
          params.editorial_meta_v_album,
          params.editorial_meta_v_label,
          params.editorial_meta_v_year,
        ]
      : [
          params.editorial_meta_h_album,
          params.editorial_meta_h_label,
          params.editorial_meta_h_year,
        ],
  );
}

function fillEndScreen(params: Params) {
  el.pEndEnabled.checked = params.end_screen_enabled;
  el.pEndDuration.value = String(params.end_screen_duration);
  el.pEndTiktok.checked = params.tiktok_end_screen_enabled;
  el.pEndTiktokDuration.value = String(params.tiktok_end_screen_duration);
  el.pEndSubscribe.checked = params.end_screen_show_subscribe_video;
  el.pEndTransition.value = params.end_screen_transition;
  el.pEndFade.checked = params.end_screen_audio_fade;
  el.pEndMessage.value = params.end_screen_message;
  el.pEndCta.value = params.end_screen_cta;
  el.pEndLogo.checked = params.end_screen_show_logo;
  el.pEndShowMessage.checked = params.end_screen_show_message;
  el.pEndShowCta.checked = params.end_screen_show_cta;
  el.pEndBg.value = hexOr(params.end_screen_bg, "#101010");
  el.pEndText.value = hexOr(params.end_screen_text, "#f4efe2");
  el.pEndAccent.value = hexOr(params.end_screen_accent, "#c6f24b");
  syncEndScreenUi();
}

function syncEndScreenUi() {
  const enabled = el.pEndEnabled.checked;
  const vertical = el.pFormat.value === "vertical";
  // El cierre horizontal solo usa logo y animación; mensaje y llamada quedan
  // para el cierre vertical.
  el.endTiktokFields.classList.toggle("hidden", !vertical);
  el.endMessageField.classList.toggle("hidden", !vertical);
  el.endCtaField.classList.toggle("hidden", !vertical);
  el.endShowMessageField.classList.toggle("hidden", !vertical);
  el.endShowCtaField.classList.toggle("hidden", !vertical);
  const controls: (HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement)[] = [
    el.pEndDuration,
    el.pEndSubscribe,
    el.pEndTransition,
    el.pEndFade,
    el.pEndMessage,
    el.pEndCta,
    el.pEndLogo,
    el.pEndShowMessage,
    el.pEndShowCta,
    el.pEndBg,
    el.pEndText,
    el.pEndAccent,
  ];
  for (const control of controls) control.disabled = !enabled;
  el.pEndTiktokDuration.disabled = !vertical || !el.pEndTiktok.checked;
}

function renderEditorialPalettes() {
  if (editorialPalettes.length === 0) return;
  const currentPreset = editorialPalettes.find((p) => p.id === editorialChoice);
  el.editorialPaletteName.textContent = currentPreset
    ? `Variación actual: ${currentPreset.name}`
    : "Colores personalizados (manual)";
  el.editorialPalettes.replaceChildren();
  for (const preset of editorialPalettes) {
    const button = document.createElement("button");
    button.type = "button";
    button.className = "palette-swatch";
    if (preset.id === editorialChoice) button.classList.add("current");
    button.title = preset.name;
    button.setAttribute("aria-label", preset.name);
    for (const color of [preset.background, preset.support, preset.accent]) {
      const stripe = document.createElement("span");
      stripe.style.background = color;
      button.appendChild(stripe);
    }
    button.addEventListener("click", () => {
      editorialChoice = preset.id;
      if (project) project.params.editorial_palette = preset.id;
      el.pEditorialBg.value = preset.background;
      el.pEditorialSupport.value = preset.support;
      el.pEditorialAccent.value = preset.accent;
      renderEditorialPalettes();
      scheduleSave();
    });
    el.editorialPalettes.appendChild(button);
  }
}

function syncEditorialUi() {
  const template = templates.find((t) => t.id === el.pTemplate.value);
  const editorial = !!template?.editorial;
  const hasLogo = !!template?.has_logo;
  const hasArtwork = !!template?.has_artwork;
  el.editorialControls.classList.toggle("hidden", !editorial);
  el.editorialLogo.classList.toggle("hidden", !hasLogo);
  el.editorialLyricLayout.classList.toggle("hidden", !editorial);
  el.editorialMedia.classList.toggle("hidden", !editorial || !template?.has_cover);
  const controls = [
    el.pEditorialBg,
    el.pEditorialSupport,
    el.pEditorialAccent,
    el.pEditorialCover,
    el.pEditorialScale,
    el.pEditorialLogo,
    el.pEditorialLogoScale,
    el.pEditorialCoverX,
    el.pEditorialCoverY,
    el.pickBadge,
    el.resetBadge,
    el.pickLogo,
    el.resetLogo,
  ];
  for (const control of controls) control.disabled = !editorial;
  el.pEditorialLyricOffset.disabled = !editorial;
  el.pEditorialArtist.disabled = !hasArtwork;
  el.pEditorialPhoto.disabled = !hasArtwork || !el.pEditorialArtist.checked;
  el.pPhotoTextX.disabled = !hasArtwork || !el.pEditorialArtist.checked;
  el.pPhotoTextY.disabled = !hasArtwork || !el.pEditorialArtist.checked;
  const hasCover = editorial && !!template?.has_cover;
  el.pEditorialCover.disabled = !hasCover;
  el.pEditorialScale.disabled = !hasCover;
  el.pEditorialCoverX.disabled = !hasCover;
  el.pEditorialCoverY.disabled = !hasCover;
  el.pickBadge.disabled = !hasCover;
  el.resetBadge.disabled = !hasCover || !project?.params.badge_path;
  const canAdjustLogo = hasLogo;
  const customLogo = !!project?.params.editorial_logo_path;
  if (
    project &&
    !usesLogoParams({
      customized: project.params.logo_customized,
      hasCustomPath: customLogo,
      hasWordmark: !!template?.has_wordmark,
    })
  ) {
    const values = logoResetValues({
      scale: template?.default_logo_scale ?? null,
      x: template?.default_logo_x ?? null,
      y: template?.default_logo_y ?? null,
    });
    el.pEditorialLogoScale.value = String(values.scale);
    el.pEditorialLogoX.value = String(values.x);
    el.pEditorialLogoY.value = String(values.y);
  }
  el.pEditorialLogo.disabled = !hasLogo;
  el.pEditorialLogoScale.disabled = !canAdjustLogo || !el.pEditorialLogo.checked;
  el.pEditorialLogoX.disabled = !canAdjustLogo || !el.pEditorialLogo.checked;
  el.pEditorialLogoY.disabled = !canAdjustLogo || !el.pEditorialLogo.checked;
  el.pickLogo.disabled = !hasLogo;
  // Siempre disponible: también limpia una posición global vieja de
  // `plantillas.json` que la UI no puede detectar por sí sola.
  el.resetLogo.disabled = !hasLogo;
  syncLogoUi();
}

function syncBadgeUi() {
  if (!project) return;
  const custom = !!project.params.badge_path;
  el.badgeStatus.textContent = custom
    ? "Imagen personalizada."
    : project.has_badge
      ? "Portada del audio."
      : "Sin imagen; el espacio queda vacío.";
  el.resetBadge.disabled = !custom;
}

function syncLogoUi() {
  if (!project) return;
  const template = templates.find((t) => t.id === el.pTemplate.value);
  const hasLogo = !!template?.has_logo;
  const custom = !!project.params.editorial_logo_path;
  if (custom) {
    el.logoStatus.textContent = "Logotipo personalizado.";
  } else if (template?.has_wordmark) {
    el.logoStatus.textContent = "Logotipo de la plantilla.";
  } else {
    el.logoStatus.textContent = "Logotipo del canal.";
  }
  el.resetLogo.textContent = template?.has_wordmark
    ? "Usar el de la plantilla"
    : "Usar el del canal";
  el.resetLogo.disabled = !hasLogo;
}

/** El logo dejó de estar de fábrica: sus valores pasan a mandar sobre el manifiesto. */
function markLogoCustomized() {
  if (project && !project.params.logo_customized) {
    project.params.logo_customized = true;
  }
}

// --- reproducción ---------------------------------------------------------

// Reloj de respaldo: si el audio no puede sonar (por ejemplo, un formato que el
// webview no decodifica), la animación igual avanza a velocidad real.
let clockBaseMs = 0;
let clockStart = 0;

function currentTimeMs(): number {
  // En pausa manda el cabezal visible: el reloj de respaldo solo avanza
  // mientras se reproduce (si no, editar en pausa evaluaba un tiempo falso).
  if (!playing) return Math.max(0, Number(el.scrub.value) || 0);
  if (!audio.paused && !audio.ended && audio.readyState >= 2) {
    return audio.currentTime * 1000;
  }
  return clockBaseMs + (performance.now() - clockStart);
}

/** Fin efectivo del clip: en vertical manda `to`; en horizontal, todo el audio.
 * Ignorar `to` en horizontal evita que un `clip_to` viejo, guardado por un
 * perfil vertical, silencie la canción al entrar en el fundido del cierre. */
/** Límites del clip tal como los usa preview, guardado y exportación. */
function clipInputs(format = el.pFormat.value): { fromS: number; toS: number } {
  const durationS = Math.max(0, (project?.duration_ms ?? 0) / 1000);
  if (format !== "vertical") return { fromS: 0, toS: durationS };
  const rawFrom = Number(el.from.value);
  const rawTo = Number(el.to.value);
  const fromS = Number.isFinite(rawFrom)
    ? Math.min(Math.max(rawFrom, 0), durationS)
    : 0;
  const toS =
    Number.isFinite(rawTo) && rawTo > 0
      ? Math.min(rawTo, durationS)
      : durationS;
  return { fromS, toS };
}

function clipEndMs(): number {
  if (!project) return 0;
  const { toS } = clipInputs();
  return Math.max(1, Math.min(project.duration_ms, Math.round(toS * 1000)));
}

/** Duración del documento activo (canción o rockola), en milisegundos. */
function activeDurationMs(): number {
  if (rockola) return rockola.project.audio.duration_ms;
  return project?.duration_ms ?? 0;
}

/** Rango del clip que se está previsualizando, en milisegundos. */
function clipRangeMs(): { start: number; end: number } {
  if (rockola) return { start: 0, end: rockola.project.audio.duration_ms };
  if (!project) return { start: 0, end: 0 };
  const { fromS, toS } = clipInputs();
  const start = Math.round(fromS * 1000);
  const end = Math.round(toS * 1000);
  return end > start ? { start, end } : { start: 0, end: project.duration_ms };
}

/** Recarga el audio desde el archivo del proyecto y espera a que esté listo. */
async function reloadAudioSource(positionMs: number): Promise<boolean> {
  if (!project) return false;
  audio.pause();
  audio.src = convertFileSrc(project.path);
  audio.load();
  const ready = await new Promise<boolean>((resolve) => {
    let settled = false;
    const finish = (ok: boolean) => {
      if (settled) return;
      settled = true;
      audio.removeEventListener("loadedmetadata", onReady);
      audio.removeEventListener("error", onError);
      window.clearTimeout(timer);
      resolve(ok);
    };
    const onReady = () => finish(true);
    const onError = () => finish(false);
    const timer = window.setTimeout(
      () => finish(!audio.error && audio.readyState >= 1),
      4000,
    );
    audio.addEventListener("loadedmetadata", onReady);
    audio.addEventListener("error", onError);
  });
  if (!ready) return false;
  try {
    audio.currentTime = Math.max(0, positionMs) / 1000;
  } catch {
    // Algunos webviews todavía no aceptan currentTime sin metadata completa.
  }
  audio.volume = effectiveVolume(positionMs);
  return true;
}

function stopPlayback() {
  playing = false;
  audio.pause();
  audio.volume = volumeLevel;
  el.play.textContent = "▶";
  el.play.title = "Reproducir (espacio)";
  // Al pausar se recupera la resolución completa. `force` es obligatorio:
  // durante el play casi siempre hay un fotograma en vuelo y, sin él, la
  // petición se descarta y la pausa se queda en 960 px.
  if (project || rockola) void requestFrame(Number(el.scrub.value), true);
}

let scrubbing = false;
el.scrub.addEventListener("pointerdown", () => {
  scrubbing = true;
});
window.addEventListener("pointerup", () => {
  scrubbing = false;
});

function startPlayback() {
  if (!project && !rockola) return;
  const range = clipRangeMs();
  const current = Number(el.scrub.value);
  if (current >= range.end - 100 || current < range.start) {
    el.scrub.value = String(Math.round(range.start));
  }
  if (volumeLevel === 0) {
    setStatus(
      "El audio está silenciado. Pulsa el icono del altavoz para escucharlo.",
      "info",
    );
  }

  clockBaseMs = Number(el.scrub.value);
  clockStart = performance.now();
  // Si una escritura de tags dejó el elemento sin fuente, se recupera antes
  // de arrancar. Así el reloj de respaldo no tapa un audio roto.
  if (!audio.src || audio.error || audio.readyState === 0) {
    const srcPath = rockola ? rockola.audio_path : project?.path;
    if (srcPath) {
      audio.src = convertFileSrc(srcPath);
      audio.load();
    }
  }
  try {
    audio.currentTime = clockBaseMs / 1000;
  } catch {
    // La fuente recién cargada puede rechazar currentTime hasta tener metadata.
  }
  audio.volume = effectiveVolume(clockBaseMs);
  playing = true;
  el.play.textContent = "❚❚";
  el.play.title = "Pausar (espacio)";

  audio.play().catch((e: DOMException) => {
    // Sin audio disponible, el reloj de respaldo mantiene la animación; pero
    // el usuario merece saber que no hay sonido.
    if (e?.name !== "AbortError") {
      setStatus(
        "No se pudo reproducir el audio. Vuelve a abrir la canción o prueba otra vez.",
        "error",
      );
    }
  });

  const loop = () => {
    if (!playing) return;
    let t = currentTimeMs();

    const duration = activeDurationMs();
    if (duration > 0 && t >= duration) {
      t = duration;
      stopPlayback();
    }

    // Mientras el usuario arrastra el deslizador, el pulso no le pisa el valor
    // al cursor: la posición la manda su dedo, no el reloj.
    if (!scrubbing) {
      el.scrub.value = String(Math.round(t));
      setRangeFill(el.scrub);
    }
    if (!lyricsScrubbing) {
      el.lyricsScrub.value = String(Math.round(t));
      setRangeFill(el.lyricsScrub);
    }
    el.time.textContent = mmss(t);
    el.lyricsTime.textContent = mmssPrecise(t);
    audio.volume = effectiveVolume(t);
    void requestFrame(t);

    if (playing) window.requestAnimationFrame(loop);
  };
  window.requestAnimationFrame(loop);
}

/** Detiene la reproducción y devuelve el cabezal al inicio. */
function stopAndRewind() {
  playing = false;
  audio.pause();
  audio.currentTime = 0;
  el.play.textContent = "▶";
  el.play.title = "Reproducir (espacio)";
  el.scrub.value = "0";
  el.lyricsScrub.value = "0";
  updateTime(0);
  el.lyricsTime.textContent = mmssPrecise(0);
  void requestFrame(0, true);
}

el.play.addEventListener("click", () => {
  if (playing) stopPlayback();
  else startPlayback();
});

el.stop.addEventListener("click", stopAndRewind);
el.lyricsStop.addEventListener("click", stopAndRewind);

audio.addEventListener("ended", () => stopPlayback());

// --- rockola (video largo sin letra) --------------------------------------

/** Proyecto rockola abierto en la ventana, o `null` si manda la canción. */
let rockola: RockolaView | null = null;

const escAttr = (s: string): string =>
  s.replace(
    /[&<>"']/g,
    (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!,
  );

function rockolaLyricsText(lines: RockolaLine[]): string {
  return lines
    .map((l) =>
      l.blank ? "" : l.start_ms != null ? `[${mmssPrecise(l.start_ms)}] ${l.text}` : l.text,
    )
    .join("\n");
}

function parseRockolaLyrics(text: string): RockolaLine[] {
  return text.split(/\r?\n/).map((raw) => {
    const line = raw.trimEnd();
    if (line.trim() === "") {
      return { text: "", start_ms: null, end_ms: null, blank: true };
    }
    const m = /^\[(\d+):(\d{1,2})(?:[.:](\d+))?\]\s*(.*)$/.exec(line.trim());
    if (m) {
      const frac = (m[3] ?? "0").padEnd(3, "0").slice(0, 3);
      return {
        text: m[4] ?? "",
        start_ms: (Number(m[1]) * 60 + Number(m[2])) * 1000 + Number(frac),
        end_ms: null,
        blank: false,
      };
    }
    return { text: line.trim(), start_ms: null, end_ms: null, blank: false };
  });
}

function rockolaRelPath(abs: string): string {
  if (!rockola) return abs;
  const norm = (s: string) => s.replace(/\//g, "\\");
  const base = norm(rockola.base_dir).replace(/\\+$/, "");
  const path = norm(abs);
  return path.toLowerCase().startsWith(`${base.toLowerCase()}\\`)
    ? path.slice(base.length + 1)
    : abs;
}

function renderRockolaEditor() {
  if (!rockola) return;
  const segHtml = rockola.project.segments
    .map((seg, i) => {
      const sec = (ms: number) => (ms / 1000).toFixed(1);
      return `<div class="rockola-card" data-seg="${i}">
        <div class="row">
          <label>Inicio (s) <input type="number" step="1" min="0" data-f="start" value="${sec(seg.start_ms)}" /></label>
          <label>Fin (s) <input type="number" step="1" min="0" data-f="end" value="${sec(seg.end_ms)}" /></label>
          <button type="button" class="secondary" data-act="seek" title="Ir a este tema">▶</button>
          <button type="button" class="secondary" data-act="del">Quitar</button>
        </div>
        <label>Título <input data-f="title" value="${escAttr(seg.meta.title ?? "")}" /></label>
        <label>Artista <input data-f="artist" value="${escAttr(seg.meta.artist ?? "")}" /></label>
        <div class="row">
          <label>Álbum <input data-f="album" value="${escAttr(seg.meta.album ?? "")}" /></label>
          <label>Año <input data-f="year" type="number" value="${seg.meta.year ?? ""}" /></label>
        </div>
        <label>Portada <input data-f="artwork" placeholder="ruta de la portada" value="${escAttr(seg.artwork_path ?? "")}" /></label>
        <button type="button" class="secondary" data-act="pick-artwork">Elegir portada…</button>
        <label>Foto del artista <input data-f="artist_photo" placeholder="ruta de la foto (opcional)" value="${escAttr(seg.artist_photo_path ?? "")}" /></label>
        <button type="button" class="secondary" data-act="pick-photo">Elegir foto…</button>
        <label>Letra (tiempos locales del tema) <textarea data-f="lyrics" rows="6">${escAttr(rockolaLyricsText(seg.lyric_lines))}</textarea></label>
      </div>`;
    })
    .join("");
  el.rockolaSegments.innerHTML =
    segHtml || `<p class="note">Sin canciones. Agrega la primera.</p>`;
  const cueHtml = rockola.project.photo_cues
    .map((cue, i) => {
      const sec = (ms: number) => (ms / 1000).toFixed(1);
      return `<div class="rockola-card" data-cue="${i}">
        <div class="row">
          <label>Inicio (s) <input type="number" step="1" min="0" data-f="start" value="${sec(cue.start_ms)}" /></label>
          <label>Fin (s) <input type="number" step="1" min="0" data-f="end" value="${sec(cue.end_ms)}" /></label>
          <button type="button" class="secondary" data-act="seek" title="Ir a esta época">▶</button>
          <button type="button" class="secondary" data-act="del">Quitar</button>
        </div>
        <label>Foto <input data-f="image" placeholder="ruta de la foto" value="${escAttr(cue.image_path)}" /></label>
        <button type="button" class="secondary" data-act="pick-image">Elegir foto…</button>
        <label>Texto de época <input data-f="caption" placeholder="1974-1979" value="${escAttr(cue.caption ?? "")}" /></label>
      </div>`;
    })
    .join("");
  el.rockolaCues.innerHTML =
    cueHtml || `<p class="note">Sin épocas: se usa la foto de cada tema.</p>`;
}

function collectRockola(): RockolaProject | null {
  if (!rockola) return null;
  const project = structuredClone(rockola.project) as RockolaProject;
  const field = (card: HTMLElement, name: string) =>
    card.querySelector<HTMLInputElement>(`[data-f="${name}"]`)?.value ?? "";
  const seconds = (card: HTMLElement, name: string) =>
    Math.max(0, Math.round((Number(field(card, name)) || 0) * 1000));
  project.segments = [...el.rockolaSegments.querySelectorAll<HTMLElement>("[data-seg]")].map(
    (card, i) => {
      const prev = project.segments[i];
      const year = Number(field(card, "year"));
      return {
        start_ms: seconds(card, "start"),
        end_ms: seconds(card, "end"),
        meta: {
          ...prev.meta,
          title: field(card, "title").trim() || null,
          artist: field(card, "artist").trim() || null,
          album: field(card, "album").trim() || null,
          year: Number.isFinite(year) && field(card, "year").trim() !== "" ? year : null,
        },
        artwork_path: field(card, "artwork").trim() || null,
        artist_photo_path: field(card, "artist_photo").trim() || null,
        lyric_lines: parseRockolaLyrics(
          card.querySelector<HTMLTextAreaElement>('[data-f="lyrics"]')?.value ?? "",
        ),
      } satisfies RockolaSegment;
    },
  );
  project.photo_cues = [...el.rockolaCues.querySelectorAll<HTMLElement>("[data-cue]")].map(
    (card) =>
      ({
        start_ms: seconds(card, "start"),
        end_ms: seconds(card, "end"),
        image_path: field(card, "image").trim(),
        caption: field(card, "caption").trim() || null,
      }) satisfies RockolaCue,
  );
  rockola.project = project;
  return project;
}

/** Deja el panel de rockola vacío, como al arrancar. */
function clearRockolaPanel() {
  el.rockolaStatus.textContent = "Sin proyecto rockola cargado.";
  el.rockolaSegments.replaceChildren();
  el.rockolaCues.replaceChildren();
  el.rockolaSave.disabled = true;
  el.rockolaExport.disabled = true;
  el.rockolaAddSegment.disabled = true;
  el.rockolaAddCue.disabled = true;
}

function rockolaStatusText(view: RockolaView): string {
  const notes: string[] = [];
  if (view.missing.length > 0) {
    notes.push(`Faltan archivos: ${view.missing.join(", ")}`);
  }
  if (view.warnings.length > 0) notes.push(view.warnings.join(" · "));
  return notes.length > 0
    ? notes.join(" · ")
    : `${view.project.segments.length} canciones · ${view.project.photo_cues.length} épocas`;
}

function enterRockola(view: RockolaView) {
  if (saving !== null) {
    window.clearTimeout(saving);
    saving = null;
  }
  // Canción y rockola no conviven en la ventana: al entrar en una se suelta
  // el proyecto de la otra para que cabezal, cierre y controles no queden
  // apuntando al documento anterior.
  project = null;
  rockola = view;
  mode = "rockola";
  frameRequest += 1;
  wordmarkPreviewToken += 1;
  pendingFrame = null;
  if (adjustingLogo) {
    adjustingLogo = false;
    logoHandle?.classList.add("hidden");
    if (logoBtn) logoBtn.textContent = "Ajustar logotipo…";
  }
  lastOut = null;
  el.open.classList.add("hidden");
  el.cancel.classList.add("hidden");
  el.scrub.value = "0";
  stopPlayback();
  syncModeControls();
  const name =
    view.path.split(/[\\/]/).pop() ||
    view.audio_path.split(/[\\/]/).pop() ||
    "rockola";
  el.file.textContent = `${name} · Rockola`;
  el.empty.classList.add("hidden");
  audio.src = convertFileSrc(view.audio_path);
  el.scrub.max = String(view.project.audio.duration_ms);
  el.scrub.value = "0";
  el.scrub.disabled = false;
  el.total.textContent = mmss(view.project.audio.duration_ms);
  el.play.disabled = false;
  el.stop.disabled = false;
  el.rockolaSave.disabled = false;
  el.rockolaExport.disabled = false;
  el.rockolaAddSegment.disabled = false;
  el.rockolaAddCue.disabled = false;
  renderRockolaEditor();
  el.rockolaStatus.textContent = rockolaStatusText(view);
  showTab("rockola");
  updateTime(0);
  void requestFrame(0, true);
}

let rockolaSaving = false;
async function saveRockola(): Promise<boolean> {
  if (!rockola || rockolaSaving) return false;
  rockolaSaving = true;
  el.rockolaSave.disabled = true;
  try {
    const project = collectRockola();
    if (!project) return false;
    let path = rockola.path;
    if (!path) {
      const stem =
        rockola.audio_path
          .split(/[\\/]/)
          .pop()
          ?.replace(/\.[^.]+$/, "") ?? "rockola";
      const picked = await save({
        defaultPath: `${rockola.base_dir}\\${stem}.kumbia-rockola.json`,
        filters: [{ name: "Proyecto rockola", extensions: ["json"] }],
      });
      if (typeof picked !== "string") return false;
      path = picked;
    }
    const view = await invoke<RockolaView>("save_rockola_project", { path, project });
    rockola = view;
    renderRockolaEditor();
    el.rockolaStatus.textContent = rockolaStatusText(view);
    setStatus("Proyecto rockola guardado.", "ok");
    return true;
  } catch (e) {
    setStatus(`No se pudo guardar la rockola: ${e}`, "error");
    return false;
  } finally {
    rockolaSaving = false;
    el.rockolaSave.disabled = !rockola;
  }
}

async function openRockolaFile() {
  let path: unknown;
  try {
    path = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Proyecto rockola", extensions: ["json"] }],
    });
  } catch (e) {
    setStatus(`No se pudo abrir el diálogo de archivo: ${e}`, "error");
    return;
  }
  if (typeof path !== "string") return;
  try {
    enterRockola(await invoke<RockolaView>("load_rockola_project", { path }));
  } catch (e) {
    setStatus(`No se pudo abrir la rockola: ${e}`, "error");
  }
}

el.pickRockola.addEventListener("click", () => void openRockolaFile());
el.rockolaOpen.addEventListener("click", () => void openRockolaFile());

el.rockolaNew.addEventListener("click", async () => {
  let path: unknown;
  try {
    path = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Audio maestro", extensions: ["mp3", "flac", "m4a", "wav"] }],
    });
  } catch (e) {
    setStatus(`No se pudo abrir el diálogo de archivo: ${e}`, "error");
    return;
  }
  if (typeof path !== "string") return;
  try {
    enterRockola(await invoke<RockolaView>("new_rockola_project", { audioPath: path }));
  } catch (e) {
    setStatus(`No se pudo crear la rockola: ${e}`, "error");
  }
});

el.rockolaSave.addEventListener("click", () => void saveRockola());

el.rockolaExport.addEventListener("click", async () => {
  if (!rockola || exporting || !(await saveRockola())) return;
  const stem =
    rockola.audio_path
      .split(/[\\/]/)
      .pop()
      ?.replace(/\.[^.]+$/, "") ?? "rockola";
  let out: string | null = null;
  try {
    out = await save({
      defaultPath: `${rockola.base_dir}\\${stem}.mp4`,
      filters: [{ name: "Video MP4", extensions: ["mp4"] }],
    });
  } catch (e) {
    setStatus(`No se pudo abrir el diálogo de guardado: ${e}`, "error");
    return;
  }
  if (typeof out !== "string") return;

  stopPlayback();
  beginExportUi("rockola");
  try {
    const s = await invoke<ClipSummary>("export_rockola", { out, fromS: 0, seconds: null });
    lastOut = s.out;
    el.open.classList.remove("hidden");
    el.progress.style.width = "100%";
    el.progressPct.textContent = "100 %";
    el.progressEta.textContent = "Listo";
    playExportDoneSound();
    const detail = `${s.frames} fotogramas en ${s.elapsed_s.toFixed(1)} s.`;
    setStatus(
      s.warnings.length > 0
        ? `Rockola exportada con avisos: ${s.warnings.join("; ")} (${detail})`
        : `Rockola exportada: ${detail}`,
      s.warnings.length > 0 ? "info" : "ok",
    );
  } catch (e) {
    setStatus(`No se pudo exportar la rockola: ${e}`, "error");
    el.progress.style.width = "0%";
    el.progressPct.textContent = "0 %";
    el.progressEta.textContent = "";
  } finally {
    endExportUi();
  }
});

el.rockolaAddSegment.addEventListener("click", () => {
  const project = collectRockola();
  if (!project) return;
  const last = project.segments[project.segments.length - 1];
  const start = last ? last.end_ms : 0;
  const end = Math.min(project.audio.duration_ms, start + 180_000);
  project.segments.push({
    start_ms: start,
    end_ms: Math.max(end, start + 1_000),
    meta: {
      title: null,
      artist: null,
      album: null,
      year: null,
      label: null,
      catalog: null,
      bpm: null,
    },
    artwork_path: null,
    artist_photo_path: null,
    lyric_lines: [],
  });
  renderRockolaEditor();
});

el.rockolaAddCue.addEventListener("click", () => {
  const project = collectRockola();
  if (!project) return;
  const last = project.photo_cues[project.photo_cues.length - 1];
  const start = last ? last.end_ms : 0;
  project.photo_cues.push({
    start_ms: start,
    end_ms: Math.min(project.audio.duration_ms, start + 180_000),
    image_path: "",
    caption: null,
  });
  renderRockolaEditor();
});

async function rockolaCardClick(ev: MouseEvent, kind: "seg" | "cue") {
  const btn = (ev.target as HTMLElement).closest<HTMLElement>("[data-act]");
  if (!btn || !rockola) return;
  const card = btn.closest<HTMLElement>(`[data-${kind}]`);
  if (!card) return;
  const idx = Number(card.dataset[kind] ?? -1);
  const act = btn.dataset.act;
  if (act === "seek") {
    const project = collectRockola();
    const item =
      kind === "seg" ? project?.segments[idx] : project?.photo_cues[idx];
    if (item) {
      audio.currentTime = item.start_ms / 1000;
      el.scrub.value = String(item.start_ms);
      updateTime(item.start_ms);
      void requestFrame(item.start_ms, true);
    }
    return;
  }
  if (act === "del") {
    const project = collectRockola();
    if (!project) return;
    if (kind === "seg") project.segments.splice(idx, 1);
    else project.photo_cues.splice(idx, 1);
    renderRockolaEditor();
    return;
  }
  if (act === "pick-artwork" || act === "pick-photo" || act === "pick-image") {
    let path: unknown;
    try {
      path = await open({
        multiple: false,
        directory: false,
        filters: [{ name: "Imagen", extensions: ["png", "jpg", "jpeg", "webp"] }],
      });
    } catch (e) {
      setStatus(`No se pudo abrir el diálogo de imagen: ${e}`, "error");
      return;
    }
    if (typeof path !== "string") return;
    const fieldName =
      act === "pick-artwork" ? "artwork" : act === "pick-photo" ? "artist_photo" : "image";
    const input = card.querySelector<HTMLInputElement>(`[data-f="${fieldName}"]`);
    if (input) input.value = rockolaRelPath(path);
  }
}

el.rockolaSegments.addEventListener("click", (ev) => void rockolaCardClick(ev, "seg"));
el.rockolaCues.addEventListener("click", (ev) => void rockolaCardClick(ev, "cue"));

// --- eventos --------------------------------------------------------------

el.pick.addEventListener("click", async () => {
  let path: unknown;
  try {
    path = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Audio", extensions: ["mp3", "flac", "m4a", "wav"] }],
    });
  } catch (e) {
    setStatus(`No se pudo abrir el diálogo de archivo: ${e}`, "error");
    return;
  }
  if (typeof path !== "string") return;
  await openAudioFile(path);
});

async function openAudioFile(path: string): Promise<boolean> {
  // Una escritura pendiente del proyecto anterior debe terminar antes de
  // abrir otra sesión: si no, un apply_params viejo podría caer sobre la
  // canción nueva. Si falla, se conserva lo que ya estaba abierto.
  if (saving !== null || queuedSave !== null || saveInFlight) {
    if (!(await flushSave())) return false;
  }
  rockola = null;
  clearRockolaPanel();
  mode = "song";
  frameRequest += 1;
  wordmarkPreviewToken += 1;
  pendingFrame = null;
  syncModeControls();
  if (activeTab === "rockola") showTab("cancion");
  stopPlayback();
  el.file.textContent = path.split(/[\\/]/).pop() ?? path;
  el.empty.textContent = "Leyendo…";
  el.empty.classList.remove("hidden");
  setStatus("Abriendo…");

  try {
    const view = await invoke<ProjectView>("open_audio", { path });
    project = view;

    fillMeta(view.meta);
    fillParams(view.params, view.fps);

    el.scrub.max = String(view.duration_ms);
    el.scrub.disabled = false;
    el.total.textContent = mmss(view.duration_ms);

    el.play.disabled = false;
    el.stop.disabled = false;
    syncModeControls();

    // Fuente de audio de la previsualización.
    audio.src = convertFileSrc(path);

    if (!view.has_lyrics) {
      el.scrub.value = "0";
      audio.currentTime = 0;
      updateTime(0);
      el.empty.textContent =
        "Este audio no tiene letra. Usa «Editar y sincronizar…», en la pestaña Letra, para escribirla y sincronizarla.";
      el.empty.classList.remove("hidden");
      setStatus(
        "El archivo no tiene letra: puedes escribirla en «Editar y sincronizar…», en la pestaña Letra.",
        "info",
      );
      return true;
    }

    const start = view.marks_ms.length ? Math.max(0, view.marks_ms[0] - 700) : 0;
    el.scrub.value = String(start);
    setRangeFill(el.scrub);
    el.time.textContent = mmss(start);

    await requestFrame(start, true);
    if (view.sidecar_warning) {
      // El proyecto guardado junto al audio no se pudo leer: avisa en la
      // barra de estado (hay una copia .bak resguardada por el backend).
      setStatus(view.sidecar_warning, "error");
    } else {
      setStatus(
        `${view.synced} de ${view.verses} versos sincronizados, ${view.stanzas} estrofas.`,
        "ok",
      );
    }
    return true;
  } catch (e) {
    el.empty.textContent = "No se pudo abrir";
    el.empty.classList.remove("hidden");
    syncModeControls();
    setStatus(`Error: ${e}`, "error");
    return false;
  }
}

el.scrub.addEventListener("input", () => {
  const t = Number(el.scrub.value);
  updateTime(t);
  // Buscar en la pista no corta la reproducción: el audio salta y sigue.
  if (playing) {
    clockBaseMs = t;
    clockStart = performance.now();
    if (!audio.paused) audio.currentTime = t / 1000;
  }
  void requestFrame(t, true);
});

[
  el.pFicha,
  el.pArtworkFit,
  el.pFps,
  el.pStyle,
  el.pPalette,
  el.pBackdrop,
  el.pBackdropDirection,
  el.pUnderline,
  el.pHighlight,
  el.pLyricAlign,
  el.pLyricLines,
].forEach((input) => input.addEventListener("change", () => scheduleSave()));

// Los datos de la ficha se actualizan mientras se escriben, como los demás
// textos: el preview no espera a salir del campo.
for (const input of [el.mArtist, el.mTitle, el.mAlbum, el.mYear, el.mLabel]) {
  input.addEventListener("input", () => scheduleSave(300));
}

el.metaAdjustField.addEventListener("change", syncMetaAdjust);
el.metaAdjustColor.addEventListener("input", () => {
  el.metaAdjustAuto.checked = false;
  setMetaOverride({ color: el.metaAdjustColor.value });
});
el.metaAdjustAuto.addEventListener("change", () => {
  setMetaOverride({
    color: el.metaAdjustAuto.checked ? null : el.metaAdjustColor.value,
  });
});
el.metaAdjustReset.addEventListener("click", () => {
  metaOverrides = {};
  el.pMetaGroupX.value = "0";
  el.pMetaGroupY.value = "0";
  el.pMetaGroupScale.value = "1";
  syncMetaAdjust();
  syncRangeReadouts();
  scheduleSave();
});
syncMetaAdjust();

el.pFont.addEventListener("change", () => {
  populateWeights(el.pLyricWeight.value, true);
  updateFontPreview();
  scheduleSave(80);
});
el.pLyricWeight.addEventListener("change", () => scheduleSave(80));

/**
 * Único enchufe de todas las barras de parámetro: al mover una, se repinta
 * su lectura, se guarda con el retardo habitual y —solo en las del
 * logotipo— se marca que el usuario tomó el mando de su posición.
 * El valor escrito a mano y el botón de restablecer llegan aquí porque
 * disparan el mismo evento `input` sobre la barra.
 */
const LOGO_RANGE_IDS = new Set([
  "p-editorial-logo-scale",
  "p-editorial-logo-x",
  "p-editorial-logo-y",
]);
for (const { input } of rangeReadouts) {
  input.addEventListener("input", () => {
    if (LOGO_RANGE_IDS.has(input.id)) markLogoCustomized();
    syncRangeReadouts();
    scheduleSave(150);
  });
}

const manualBackdrop = () => {
  el.pBackdrop.value = "manual";
  scheduleSave();
};
el.pBackdropColor.addEventListener("input", manualBackdrop);
el.pBackdropGlow.addEventListener("input", manualBackdrop);
// Al cambiar el tipo de fondo se activan o desactivan sus colores al momento.
el.pBackdrop.addEventListener("change", () => syncFormatUi());

el.pLyricColor.addEventListener("input", () => {
  el.pLyricColor.dataset.auto = "0";
  el.lyricColorAuto.disabled = false;
  scheduleSave();
});
el.lyricColorAuto.addEventListener("click", () => {
  setLyricColor("auto");
  scheduleSave();
});

el.resetFamilyType.addEventListener("click", () => {
  const template = templates.find((t) => t.id === el.pTemplate.value);
  const family = familyOf(template);
  // Restaura SOLO tipografía. El estilo, la paleta, el subrayado y el fondo
  // son del usuario y se conservan, como antes del contrato de familias.
  const current = readTypeProfile();
  const profile: TypeProfile = {
    ...defaultTypeProfile(template),
    lyric_style: current.lyric_style,
    palette: current.palette,
    underline: current.underline,
    backdrop_palette: current.backdrop_palette,
    backdrop_color: current.backdrop_color,
    backdrop_glow: current.backdrop_glow,
    backdrop_intensity: current.backdrop_intensity,
    backdrop_direction: current.backdrop_direction,
  };
  familyProfiles[family] = profile;
  activeFamily = family;
  applyTypeProfile(profile, template);
  syncFormatUi();
  scheduleSave();
  setStatus("Tipografía de la familia restaurada.", "ok");
});

el.resetFamily.addEventListener("click", async () => {
  if (!project || exporting) return;
  const template = templates.find((t) => t.id === el.pTemplate.value);
  const family = familyOf(template);
  const info = familyInfo(family);
  let confirmed = false;
  try {
    confirmed = await confirmDialog(
      `Se reinician la tipografía y el color de la familia ${info.label}. ` +
        "No cambia la letra, la ficha, la portada ni la insignia.\n\n" +
        "Esta acción sobrescribe los ajustes guardados de esta canción en esa familia.",
      {
        title: `Restablecer ${info.label}`,
        kind: "warning",
        okLabel: "Restablecer",
        cancelLabel: "Cancelar",
      },
    );
  } catch (e) {
    setStatus(`No se pudo pedir confirmación: ${e}`, "error");
    return;
  }
  if (!confirmed) return;

  const profile = defaultTypeProfile(template);
  familyProfiles[family] = profile;
  activeFamily = family;
  applyTypeProfile(profile, template);

  // El resaltado y la variación editorial son de la plantilla: keyados por
  // los booleans del motor, no por nombre de familia. El resto del look ya
  // lo aplicó el perfil.
  if (template?.default_highlight) {
    el.pHighlight.value = template.default_highlight;
  }
  if (template?.editorial) {
    editorialChoice = template?.default_editorial_palette ?? "referencia";
    const preset = editorialPreset(editorialChoice);
    if (preset) {
      el.pEditorialBg.value = preset.background;
      el.pEditorialSupport.value = preset.support;
      el.pEditorialAccent.value = preset.accent;
    }
    el.pEditorialArtist.checked = !template?.glossy;
    el.pEditorialCover.checked = true;
    el.pEditorialScale.value = "1";
    renderEditorialPalettes();
  }

  syncFormatUi();
  scheduleSave();
  setStatus(`Familia ${info.label} restablecida.`, "ok");
});

const manualEditorial = () => {
  editorialChoice = "manual";
  if (project) project.params.editorial_palette = "manual";
  renderEditorialPalettes();
  scheduleSave();
};
for (const input of [
  el.pEditorialBg,
  el.pEditorialSupport,
  el.pEditorialAccent,
]) {
  input.addEventListener("input", manualEditorial);
}
el.pEditorialArtist.addEventListener("change", () => {
  syncEditorialUi();
  scheduleSave();
});
el.pEditorialPhoto.addEventListener("input", () => scheduleSave(400));
el.pEditorialCover.addEventListener("change", () => scheduleSave());
el.pEditorialLogo.addEventListener("change", () => {
  syncEditorialUi();
  scheduleSave(120);
});
// Las barras de tamaño y posición (disco, logotipo y letra) se enchufan una
// sola vez en el bloque genérico de barras, junto a las demás.

el.pEndEnabled.addEventListener("change", () => {
  syncEndScreenUi();
  applyVolume(volumeLevel);
  scheduleSave(80);
});
el.pEndTiktok.addEventListener("change", () => {
  syncEndScreenUi();
  applyVolume(volumeLevel);
  scheduleSave(80);
});
for (const control of [
  el.pEndDuration,
  el.pEndTiktokDuration,
  el.pEndSubscribe,
  el.pEndTransition,
  el.pEndFade,
  el.pEndLogo,
  el.pEndShowMessage,
  el.pEndShowCta,
]) {
  control.addEventListener("change", () => {
    applyVolume(volumeLevel);
    scheduleSave(120);
  });
}
for (const control of [el.pEndMessage, el.pEndCta]) {
  control.addEventListener("input", () => scheduleSave(300));
}
for (const control of [el.pEndBg, el.pEndText, el.pEndAccent]) {
  control.addEventListener("input", () => scheduleSave(150));
}

el.pickBadge.addEventListener("click", async () => {
  if (!project) return;
  let path: unknown;
  try {
    path = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Imagen", extensions: ["png", "jpg", "jpeg", "webp"] }],
    });
  } catch (e) {
    setStatus(`No se pudo abrir el diálogo de imagen: ${e}`, "error");
    return;
  }
  if (typeof path !== "string") return;
  const previous = project.params.badge_path;
  project.params.badge_path = path;
  const ok = await saveNow();
  if (!ok) project.params.badge_path = previous;
  syncBadgeUi();
});
el.resetBadge.addEventListener("click", async () => {
  if (!project) return;
  const previous = project.params.badge_path;
  project.params.badge_path = null;
  const ok = await saveNow();
  if (!ok) project.params.badge_path = previous;
  syncBadgeUi();
});

el.pickLogo.addEventListener("click", async () => {
  if (!project) return;
  let path: unknown;
  try {
    path = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Imagen", extensions: ["png", "jpg", "jpeg", "webp"] }],
    });
  } catch (e) {
    setStatus(`No se pudo abrir el diálogo de imagen: ${e}`, "error");
    return;
  }
  if (typeof path !== "string") return;
  const previous = project.params.editorial_logo_path;
  project.params.editorial_logo_path = path;
  const ok = await saveNow();
  if (!ok) project.params.editorial_logo_path = previous;
  syncLogoUi();
});

el.resetLogo.addEventListener("click", async () => {
  if (!project) return;
  const template = templates.find((t) => t.id === el.pTemplate.value);
  const previous = {
    path: project.params.editorial_logo_path,
    customized: project.params.logo_customized,
    scale: project.params.editorial_logo_scale,
    x: project.params.editorial_logo_x,
    y: project.params.editorial_logo_y,
  };
  try {
    await invoke("clear_wordmark", { template: el.pTemplate.value });
  } catch {
    // Si no había posición global vieja, no hay nada que limpiar.
  }
  const reset = logoResetValues({
    scale: template?.default_logo_scale ?? null,
    x: template?.default_logo_x ?? null,
    y: template?.default_logo_y ?? null,
  });
  project.params.editorial_logo_path = null;
  project.params.logo_customized = false;
  project.params.editorial_logo_scale = reset.scale;
  project.params.editorial_logo_x = reset.x;
  project.params.editorial_logo_y = reset.y;
  el.pEditorialLogoScale.value = String(reset.scale);
  el.pEditorialLogoX.value = String(reset.x);
  el.pEditorialLogoY.value = String(reset.y);
  const ok = await saveNow();
  if (!ok) {
    project.params.editorial_logo_path = previous.path;
    project.params.logo_customized = previous.customized;
    project.params.editorial_logo_scale = previous.scale;
    project.params.editorial_logo_x = previous.x;
    project.params.editorial_logo_y = previous.y;
  }
  syncEditorialUi();
  syncLogoUi();
});

// Al cambiar de formato se guarda la composición del saliente y se carga la del
// entrante. La canción, la letra, los metadatos y los archivos elegidos siguen
// siendo los mismos; tamaños, colores, posición, cierre y recorte no se copian.
el.pPreviewQuality.addEventListener("change", () => {
  previewQuality = el.pPreviewQuality.value as PreviewQuality;
  try {
    localStorage.setItem(PREVIEW_QUALITY_KEY, previewQuality);
  } catch {
    // La preferencia no se persiste, pero la sesión actual la respeta.
  }
  syncPreviewQualityNote();
  if (project) void requestFrame(Number(el.scrub.value), true);
});

el.pFormat.addEventListener("change", () => {
  if (!project) {
    syncFormatUi();
    return;
  }
  const nextFormat = el.pFormat.value;
  const previousFormat = project.params.format;
  if (nextFormat === previousFormat) return;

  const outgoing = currentParams({
    format: previousFormat,
    template: el.pTemplate.value || null,
  });
  const profiles: FormatProfiles = { ...project.format_profiles };
  profiles[previousFormat] = {
    params: outgoing,
    fps: Number(el.pFps.value),
  };
  const target = profiles[nextFormat];
  if (!target) {
    el.pFormat.value = previousFormat;
    setStatus("No se encontró la configuración de ese formato.", "error");
    return;
  }
  for (const snapshot of Object.values(profiles)) {
    syncSharedParams(snapshot.params, outgoing);
  }

  project.format_profiles = profiles;
  project.params = { ...target.params };
  project.fps = target.fps;
  fillParams(target.params, target.fps);
  if (saving !== null) {
    window.clearTimeout(saving);
    saving = null;
  }
  void saveNow();
});

el.pTemplate.addEventListener("change", () => {
  // El perfil de la familia anterior ya está en los controles: se guarda antes
  // de que el selector cambie de identidad. El perfil lleva tipografía y
  // aspecto: cruzar de familia restaura lo de la destino, cambiar de variante
  // dentro de la misma familia conserva lo que el usuario tenía.
  captureActiveTypeProfile();
  const template = templates.find((t) => t.id === el.pTemplate.value);
  const family = familyOf(template);
  const sameFamily = family === activeFamily;
  const stored = project?.params;
  const glossy = !!template?.glossy;
  // Cambiar de variante dentro de la misma familia conserva lo que el usuario
  // tenía (incluidos artista, portada, variación y colores). Solo al cruzar
  // de familia se parte de los valores de fábrica de la plantilla destino.
  if (!sameFamily) {
    el.pEditorialArtist.checked = template?.editorial
      ? (stored?.editorial_show_artist ?? !glossy)
      : (stored?.photo_text_enabled ?? false);
    // La ficha y el resaltado son de la plantilla, no del perfil de familia:
    // se aplican desde el manifiesto al saltar a Gradiente o Editorial, como hoy.
    if (template?.gradient || template?.editorial) {
      if (template.default_ficha) el.pFicha.value = template.default_ficha;
      if (template.default_highlight) el.pHighlight.value = template.default_highlight;
    }
    if (template?.editorial) {
      editorialChoice = template.default_editorial_palette ?? "referencia";
      const preset = editorialPreset(editorialChoice);
      if (preset) {
        el.pEditorialBg.value = preset.background;
        el.pEditorialSupport.value = preset.support;
        el.pEditorialAccent.value = preset.accent;
      }
      el.pEditorialArtist.checked = !template?.glossy;
      el.pEditorialCover.checked = true;
      el.pEditorialScale.value = "1";
      renderEditorialPalettes();
    }
  }
  const profile = familyProfiles[family] ?? defaultTypeProfile(template);
  familyProfiles[family] = profile;
  activeFamily = family;
  applyTypeProfile(profile, template);
  // La visibilidad de los controles depende de la plantilla, no de que haya
  // una canción abierta: se refresca también en frío.
  syncFormatUi();
  scheduleSave();
});

el.pickArtwork.addEventListener("click", async () => {
  if (!project) return;
  let path: unknown;
  try {
    path = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Imagen", extensions: ["png", "jpg", "jpeg", "webp"] }],
    });
  } catch (e) {
    setStatus(`No se pudo abrir el diálogo de imagen: ${e}`, "error");
    return;
  }
  if (typeof path !== "string") return;

  const previous = project.params.artwork_path;
  const previousNone = project.params.artwork_none;
  project.params.artwork_path = path;
  project.params.artwork_none = false;
  const ok = await saveNow();
  if (!ok) {
    project.params.artwork_path = previous;
    project.params.artwork_none = previousNone;
  }
  syncArtworkUi();
});

el.resetArtwork.addEventListener("click", async () => {
  if (!project) return;
  const previous = project.params.artwork_path;
  const previousNone = project.params.artwork_none;
  project.params.artwork_path = null;
  project.params.artwork_none = false;
  const ok = await saveNow();
  if (!ok) {
    project.params.artwork_path = previous;
    project.params.artwork_none = previousNone;
  }
  syncArtworkUi();
});

el.clearArtwork.addEventListener("click", async () => {
  if (!project) return;
  const previous = project.params.artwork_path;
  const previousNone = project.params.artwork_none;
  project.params.artwork_path = null;
  project.params.artwork_none = true;
  const ok = await saveNow();
  if (!ok) {
    project.params.artwork_path = previous;
    project.params.artwork_none = previousNone;
  }
  syncArtworkUi();
});

el.resetFraming.addEventListener("click", () => {
  el.pArtworkX.value = "0.5";
  el.pArtworkY.value = "0.5";
  el.pArtworkZoom.value = "1";
  syncRangeReadouts();
  scheduleSave();
});

let resizeTimer: number | null = null;
window.addEventListener("resize", () => {
  if (!project && !rockola) return;
  if (resizeTimer !== null) window.clearTimeout(resizeTimer);
  resizeTimer = window.setTimeout(() => {
    resizeTimer = null;
    void requestFrame(Number(el.scrub.value), true);
  }, 250);
});

el.fromNow.addEventListener("click", () => {
  if (!project) return;
  const seconds = Math.max(
    0,
    Math.min(audio.currentTime, project.duration_ms / 1000),
  );
  const rounded = Math.round(seconds * 10) / 10;
  el.from.value = rounded.toFixed(1);
  const to = Number(el.to.value);
  if (!Number.isFinite(to) || to <= rounded) {
    el.to.value = (project.duration_ms / 1000).toFixed(1);
  }
  scheduleSave(120);
  setStatus(`Inicio del clip: ${mmss(rounded * 1000)}.`, "info");
});

el.toNow.addEventListener("click", () => {
  if (!project) return;
  const seconds = Math.max(
    0,
    Math.min(audio.currentTime, project.duration_ms / 1000),
  );
  const rounded = Math.round(seconds * 10) / 10;
  const from = Number(el.from.value);
  if (Number.isFinite(from) && rounded <= from) {
    setStatus("El final debe estar después del inicio.", "error");
    return;
  }
  el.to.value = rounded.toFixed(1);
  scheduleSave(120);
  setStatus(`Final del clip: ${mmss(rounded * 1000)}.`, "info");
});

for (const input of [el.from, el.to]) {
  input.addEventListener("input", () => {
    scheduleSave(250);
    if (project) void requestFrame(Number(el.scrub.value), true);
  });
}

el.export.addEventListener("click", async () => {
  if (!project || exporting) return;
  // El gesto de pulsar Exportar es la mejor ocasión para habilitar el audio
  // del aviso; después de los diálogos el navegador puede considerarlo perdido.
  ensureExportAudio();

  // Lo editado en los últimos 400 ms todavía no está guardado: sin este
  // flush, el MP4 salía con la configuración anterior sin que nadie avisara.
  if (!(await flushSave())) return;

  const { fromS, toS } = clipInputs();
  if (!Number.isFinite(fromS) || !Number.isFinite(toS) || fromS < 0) {
    setStatus("El tiempo inicial debe ser mayor o igual a 0.", "error");
    return;
  }
  const seconds = toS - fromS;
  if (seconds <= 0) {
    setStatus("El final debe ser mayor que el inicio.", "error");
    return;
  }

  const base = (project.meta.title ?? project.title ?? "clip").replace(/[\\/:*?"<>|]/g, "_");
  let out: string | null = null;
  try {
    out = await save({
      defaultPath: `${base}.mp4`,
      filters: [{ name: "Video", extensions: ["mp4"] }],
    });
  } catch (e) {
    setStatus(`No se pudo abrir el diálogo de guardado: ${e}`, "error");
    return;
  }
  if (!out) return;

  stopPlayback();
  beginExportUi("clip");

  try {
    const clip = await invoke<ClipSummary>("export_clip", {
      fromS,
      seconds,
      out,
    });
    lastOut = clip.out;
    el.open.classList.remove("hidden");
    el.progress.style.width = "100%";
    el.progressPct.textContent = "100 %";
    el.progressEta.textContent = "Listo";
    playExportDoneSound();
    // Si el audio termina antes que el rango pedido, FFmpeg corta ahí
    // (`-shortest`): el video es válido pero más corto, y hay que decirlo
    // en vez de reportar como éxito el total pedido.
    const truncated = clip.frames < clip.frames_expected;
    const detail =
      `${clip.frames} fotogramas en ${clip.elapsed_s.toFixed(1)} s ` +
      `(${clip.fps.toFixed(0)} fps), ${kb(clip.size_bytes)}.`;
    if (clip.warnings.length > 0) {
      // El video salió, pero sin algo (portada, onda, una línea): el
      // usuario decide si publicarlo así o arreglar la causa.
      setStatus(`Listo con avisos: ${clip.warnings.join("; ")}`, "info");
    } else if (truncated) {
      setStatus(
        `Listo, pero el audio termina antes: ${detail} — se pidieron ${clip.frames_expected}.`,
        "info",
      );
    } else {
      setStatus(`Listo: ${detail}`, "ok");
    }
  } catch (e) {
    setStatus(`Error: ${e}`, "error");
    el.progress.style.width = "0%";
    el.progressPct.textContent = "0 %";
    el.progressEta.textContent = "";
  } finally {
    endExportUi();
  }
});

el.cancel.addEventListener("click", async () => {
  try {
    await invoke("cancel_export");
    setStatus("Cancelando…");
  } catch (e) {
    setStatus(`No se pudo cancelar: ${e}`, "error");
  }
});

el.open.addEventListener("click", async () => {
  if (!lastOut) return;
  try {
    await invoke("open_exported_file", { path: lastOut });
  } catch (e) {
    setStatus(`No se pudo abrir el video: ${e}`, "error");
  }
});

void listen<{ done: number; total: number }>("export-progress", (event) => {
  if (!exporting) return;
  const { done, total } = event.payload;
  const pct = total > 0 ? (done / total) * 100 : 0;
  el.progress.style.width = `${pct.toFixed(1)}%`;
  el.progressPct.textContent = `${pct.toFixed(0)} %`;
  const elapsed = (performance.now() - exportStartedAt) / 1000;
  if (done <= 0) {
    el.progressEta.textContent = "Calculando…";
  } else if (done < total) {
    const remaining = ((total - done) * elapsed) / done;
    el.progressEta.textContent =
      elapsed > 0.2 && Number.isFinite(remaining)
        ? `· quedan ~${formatEta(remaining)}`
        : "";
  } else {
    el.progressEta.textContent = "· terminando";
  }
  setStatus(
    `${exportKind === "rockola" ? "Exportando rockola" : "Renderizando"}… ${pct.toFixed(0)} %`,
  );
}).catch(() => {
  // Sin el canal de progreso el render igual avisa al terminar; no se
  // interrumpe nada por no poder dibujar la barra.
});

window.addEventListener("keydown", (event) => {
  if (!el.lyricsModal.classList.contains("hidden")) return;
  if (event.code !== "Space" || (!project && !rockola)) return;
  // Mantener la tecla pulsada no debe alternar play/pause al ritmo del
  // autorepeat del teclado, con el audio entrecortándose.
  if (event.repeat) return;

  const target = event.target as HTMLElement | null;
  const tag = target?.tagName ?? "";
  const type = (target as HTMLInputElement | null)?.type ?? "";
  // Solo se ignora sobre un control interactivo: en campos de texto manda
  // escribir y en botones/sumarios manda activar (convención de Espacio).
  // En la barra de tiempo -un input de tipo range- sí reproduce.
  const interactive =
    tag === "TEXTAREA" ||
    tag === "SELECT" ||
    tag === "BUTTON" ||
    tag === "SUMMARY" ||
    tag === "A" ||
    (tag === "INPUT" && type !== "range");
  if (interactive) return;

  event.preventDefault();
  if (playing) stopPlayback();
  else startPlayback();
});

function fontLabel(id: string): string {
  if (id.startsWith("system:")) return id.slice(7);
  return fontCatalog.bundled.find((f) => f.id === id)?.label ?? id;
}

type WeightChoice = { value: string; weight: number; label: string };

const WEIGHT_CHOICES: WeightChoice[] = [
  { value: "regular", weight: 400, label: "Regular (400)" },
  { value: "medium", weight: 500, label: "Medium (500)" },
  { value: "semibold", weight: 600, label: "SemiBold (600)" },
  { value: "bold", weight: 700, label: "Bold (700)" },
  { value: "extrabold", weight: 800, label: "ExtraBold (800)" },
  { value: "black", weight: 900, label: "Black (900)" },
];

const STATIC_WEIGHT_CHOICES: WeightChoice[] = [
  { value: "normal", weight: 0, label: "Normal" },
  ...WEIGHT_CHOICES,
];

const LEGACY_WEIGHT_LABELS: Record<string, string> = {
  normal: "Normal",
  regular: "Regular (400)",
  medium: "Medium (500)",
  semibold: "SemiBold (600)",
  bold: "Bold (700)",
  extrabold: "ExtraBold (800)",
  black: "Black (900)",
};

function weightNumber(value: string, font: FontOption | undefined): number {
  if (value === "normal") return font?.base_weight ?? 400;
  return WEIGHT_CHOICES.find((choice) => choice.value === value)?.weight ?? font?.base_weight ?? 400;
}

/**
 * El peso solo se filtra en las familias con catálogo cerrado. La chicha
 * conserva los pesos históricos porque sus fuentes de una cara usan refuerzo.
 * `clamp` elige el peso real más cercano al cambiar de fuente; al abrir un
 * proyecto se conserva el valor viejo como heredado.
 */
function populateWeights(selected?: string | null, clamp = false) {
  const current = selected ?? el.pLyricWeight.value;
  const family = familyOf(templates.find((t) => t.id === el.pTemplate.value));
  const font = fontCatalog.bundled.find((f) => f.id === el.pFont.value);
  const weights = font?.weights ?? [];
  // Filtra los pesos reales solo en familias con catálogo restringido:
  // la lista de fuentes de su archivo, no un nombre de familia.
  const familyFonts = families.find((f) => f.id === family)?.fonts ?? [];
  const filtered = familyFonts.length > 0 && !!font && weights.length > 0;
  const choices =
    filtered && font
      ? WEIGHT_CHOICES.filter((choice) => weights.includes(choice.weight))
      : STATIC_WEIGHT_CHOICES;

  el.pLyricWeight.replaceChildren();
  for (const choice of choices) {
    const option = document.createElement("option");
    option.value = choice.value;
    option.textContent = choice.label;
    el.pLyricWeight.appendChild(option);
  }

  let chosen = current;
  let legacy = !!current && !choices.some((choice) => choice.value === current);
  if (legacy && clamp && filtered && font && choices.length > 0) {
    const target = weightNumber(current, font);
    const nearest = choices.reduce((best, choice) =>
      Math.abs(choice.weight - target) < Math.abs(best.weight - target) ? choice : best,
    );
    chosen = nearest.value;
    legacy = false;
  }
  if (legacy) {
    const option = document.createElement("option");
    option.value = current;
    option.textContent = `${LEGACY_WEIGHT_LABELS[current] ?? current} (heredado)`;
    el.pLyricWeight.appendChild(option);
  }
  if (chosen) el.pLyricWeight.value = chosen;

  if (legacy && font) {
    const familyName = font.label.split(" — ")[0];
    el.weightLegacy.textContent =
      `«${LEGACY_WEIGHT_LABELS[current] ?? current}» no es un peso real de ${familyName}; ` +
      "se conserva para no cambiar el render. Elige uno de los pesos disponibles.";
    el.weightLegacy.classList.remove("hidden");
  } else {
    el.weightLegacy.textContent = "";
    el.weightLegacy.classList.add("hidden");
  }
}

/** Muestra el nombre de la familia en su propia tipografía. */
function updateFontPreview() {
  const css = fontPreviewFamily(el.pFont.value);
  // La fuente elegida se ve en todas las familias (en chicha viste el
  // rótulo); sin muestra disponible el bloque se oculta, como siempre.
  if (!css) {
    el.fontPreview.classList.add("hidden");
    el.fontPreview.style.fontFamily = "";
    return;
  }
  const font = fontCatalog.bundled.find((f) => f.id === el.pFont.value);
  el.fontPreview.classList.remove("hidden");
  el.fontPreview.style.fontFamily = `${css}, sans-serif`;
  el.fontPreview.textContent = "Aa Kumbia 123";
  el.fontPreview.title = font?.label ?? "";
}

/**
 * Reconstruye el selector con las fuentes que permite la familia de la
 * plantilla activa. Una fuente guardada fuera de esa lista se conserva como
 * opción heredada para no romper proyectos viejos.
 */
function populateFonts(selected?: string | null) {
  const current = selected ?? el.pFont.value;
  const template = templates.find((t) => t.id === el.pTemplate.value);
  const allowed = template && template.fonts.length > 0 ? template.fonts : null;
  const family = familyOf(template);

  el.pFont.innerHTML = "";
  const recGroup = document.createElement("optgroup");
  recGroup.label = "Recomendadas (empaquetadas)";
  // El manifiesto manda en el orden; así cada familia muestra primero su
  // identidad base y después las alternativas.
  const bundled = allowed
    ? allowed
        .map((id) => fontCatalog.bundled.find((font) => font.id === id))
        .filter((font): font is FontOption => !!font)
    : fontCatalog.bundled.filter(
        (font) => font.families.length === 0 || font.families.includes(family),
      );
  for (const f of bundled) {
    const opt = document.createElement("option");
    opt.value = f.id;
    opt.textContent = f.label;
    const css = fontPreviewFamily(f.id);
    if (css) opt.style.fontFamily = `${css}, sans-serif`;
    recGroup.appendChild(opt);
  }
  el.pFont.appendChild(recGroup);

  // Las fuentes del sistema siguen disponibles en chicha; en las familias
  // cerradas (Gradiente/Editorial) romperían la identidad determinista.
  const systemAllowed = allowed?.filter((id) => id.startsWith("system:")) ?? [];
  if (!allowed && fontCatalog.system.length > 0) {
    const sysGroup = document.createElement("optgroup");
    sysGroup.label = "Fuentes de Windows";
    for (const family of fontCatalog.system) {
      const opt = document.createElement("option");
      opt.value = `system:${family}`;
      opt.textContent = family;
      sysGroup.appendChild(opt);
    }
    el.pFont.appendChild(sysGroup);
  } else if (systemAllowed.length > 0) {
    const sysGroup = document.createElement("optgroup");
    sysGroup.label = "Fuentes del sistema";
    for (const id of systemAllowed) {
      const family = id.slice(7);
      const opt = document.createElement("option");
      opt.value = id;
      opt.textContent = `${family} (sistema)`;
      opt.style.fontFamily = `"${family}", sans-serif`;
      sysGroup.appendChild(opt);
    }
    el.pFont.appendChild(sysGroup);
  }

  const exists = Array.from(el.pFont.options).some((opt) => opt.value === current);
  if (current && !exists) {
    const opt = document.createElement("option");
    opt.value = current;
    opt.textContent = `${fontLabel(current)} (heredada)`;
    el.pFont.appendChild(opt);
  }
  if (current) el.pFont.value = current;
  populateWeights();
  updateFontPreview();
}

/** Carga las plantillas disponibles al arrancar. */
(async () => {
  try {
    const [list, familyList, palettes] = await Promise.all([
      invoke<TemplateOption[]>("list_templates"),
      invoke<FamilyInfo[]>("list_families"),
      invoke<EditorialPalette[]>("list_editorial_palettes"),
    ]);
    templates = list;
    families = familyList;
    editorialPalettes = palettes;
    renderEditorialPalettes();
    const active = project as ProjectView | null;
    const format = active?.params.format ?? el.pFormat.value;
    const selected = active?.params.template ?? (format === "vertical" ? "T3" : "T1_POLAROID");
    populateTemplates(format, selected);
    populateFonts(el.pFont.value || active?.params.font);
    syncFormatUi();
  } catch {
    // Mantiene la opción por defecto si falla la carga.
  }
})();

/** Carga el catálogo de fuentes empaquetadas y del sistema al arrancar. */
(async () => {
  try {
    const catalog = await invoke<FontCatalog>("list_fonts");
    fontCatalog = catalog;
    const current =
      el.pFont.value || (project as ProjectView | null)?.params.font || "lilita_one";
    populateFonts(current);
  } catch {
    // Mantiene la opción por defecto si falla la enumeración.
  }
})();

/** Carga los videos del cierre para el preview. */
(async () => {
  try {
    const [subscribe, tiktok] = await Promise.all([
      invoke<ArrayBuffer>("end_screen_video", { kind: "subscribe" }),
      invoke<ArrayBuffer>("end_screen_video", { kind: "tiktok" }),
    ]);
    subscribeUrl = URL.createObjectURL(new Blob([subscribe], { type: "video/webm" }));
    tiktokUrl = URL.createObjectURL(new Blob([tiktok], { type: "video/mp4" }));
    el.endSubscribeVideo.src = subscribeUrl;
    el.endSubscribeVideo.dataset.src = subscribeUrl;
    el.endTiktokVideo.src = tiktokUrl;
    el.endTiktokVideo.dataset.src = tiktokUrl;
  } catch {
    // Sin assets el cierre sigue funcionando con su fondo estático.
  }
})();

/** Comprueba al arrancar que FFmpeg esté disponible y ofrece instalarlo. */
(async () => {
  const showMissing = () => {
    ffmpegOk = false;
    updateExportEnabled();

    const text = document.createElement("span");
    text.textContent =
      "No encuentro FFmpeg. Puedes abrir canciones y previsualizar, pero " +
      "exportar va a fallar. La app puede descargarlo una vez y guardarlo " +
      "en tus datos de usuario.";

    const actions = document.createElement("div");
    actions.className = "banner-actions";
    const install = document.createElement("button");
    install.type = "button";
    install.className = "primary";
    install.textContent = "Instalar FFmpeg";
    const note = document.createElement("span");
    note.className = "banner-note";
    note.textContent = "Descarga fija y verificada (~200 MB); no requiere administrador.";
    actions.append(install, note);

    const progress = document.createElement("div");
    progress.className = "banner-progress hidden";
    const bar = document.createElement("progress");
    bar.max = 100;
    bar.value = 0;
    const label = document.createElement("span");
    label.textContent = "Preparando…";
    progress.append(bar, label);

    el.banner.replaceChildren(text, actions, progress);
    el.banner.classList.remove("hidden");

    install.addEventListener("click", async () => {
      install.disabled = true;
      progress.classList.remove("hidden");
      bar.value = 0;
      label.textContent = "Preparando…";
      try {
        const unlisten = await listen<{
          phase: string;
          percent: number;
          message: string;
        }>("ffmpeg-install", (event) => {
          bar.value = event.payload.percent;
          label.textContent = event.payload.message;
        });
        try {
          const report = await invoke<{ ffmpeg: boolean; version: string | null }>(
            "install_ffmpeg",
          );
          if (!report.ffmpeg) throw new Error("FFmpeg no quedó disponible.");
          ffmpegOk = true;
          el.banner.classList.add("hidden");
          el.banner.replaceChildren();
          updateExportEnabled();
          setStatus("FFmpeg instalado y listo para exportar.", "ok");
        } finally {
          unlisten();
        }
      } catch (e) {
        ffmpegOk = false;
        install.disabled = false;
        label.textContent = `No se pudo instalar FFmpeg: ${e}`;
        setStatus("No se pudo instalar FFmpeg.", "error");
      }
    });
  };

  try {
    const report = await invoke<{ ffmpeg: boolean; version: string | null }>("system_check");
    if (!report.ffmpeg) showMissing();
  } catch {
    // Si la comprobación falla, no se bloquea nada: el error real aparecerá al exportar.
  }
})();

// --- revisión de letra -----------------------------------------------------
// Se añade al final y no toca el resto: usa las funciones y el estado que ya
// existen en este módulo.

// --- volumen ---------------------------------------------------------------
// Se añade al final para no tocar el resto del módulo. Este volumen es solo
// del elemento Audio de la ventana: el export lee el archivo original.

const volumeInput = document.getElementById("volume") as HTMLInputElement | null;
const muteBtn = document.getElementById("mute") as HTMLButtonElement | null;
let lastVolume = 1;
let volumeLevel = 1;

/** Factor de fade de la pantalla final; no altera el volumen elegido. */
function beginExportUi(kind: "clip" | "rockola") {
  exporting = true;
  exportKind = kind;
  el.pick.disabled = true;
  el.pickRockola.disabled = true;
  el.reset.disabled = true;
  el.lyricsOpen.disabled = true;
  el.export.disabled = true;
  el.rockolaExport.disabled = true;
  el.rockolaSave.disabled = true;
  el.rockolaNew.disabled = true;
  el.rockolaOpen.disabled = true;
  el.rockolaAddSegment.disabled = true;
  el.rockolaAddCue.disabled = true;
  el.cancel.classList.remove("hidden");
  el.open.classList.add("hidden");
  el.progress.style.width = "0%";
  el.progressPct.textContent = "0 %";
  el.progressEta.textContent = "Calculando…";
  exportStartedAt = performance.now();
  document.querySelector<HTMLElement>(".inspector")?.setAttribute("inert", "");
  setStatus(kind === "rockola" ? "Exportando rockola… puede tardar." : "Renderizando…");
}

function endExportUi() {
  exporting = false;
  el.pick.disabled = false;
  el.pickRockola.disabled = false;
  el.rockolaNew.disabled = false;
  el.rockolaOpen.disabled = false;
  el.rockolaSave.disabled = !rockola;
  el.rockolaExport.disabled = !rockola;
  el.rockolaAddSegment.disabled = !rockola;
  el.rockolaAddCue.disabled = !rockola;
  document.querySelector<HTMLElement>(".inspector")?.removeAttribute("inert");
  syncModeControls();
  el.cancel.classList.add("hidden");
}

function endScreenFadeAt(tMs: number): number {
  const params = project?.params;
  if (!project || !params?.end_screen_audio_fade) return 1;
  const active = params.end_screen_enabled || (el.pFormat.value === "vertical" && params.tiktok_end_screen_enabled);
  if (!active) return 1;
  const end = clipEndMs();
  if (end <= 0) return 1;
  if (el.pFormat.value === "vertical") {
    if (tMs < end) return 1;
    return Math.max(0, 1 - (tMs - end) / 1000);
  }
  const duration = Math.max(1, params.end_screen_duration * 1000);
  const start = Math.max(0, end - duration);
  if (tMs < start) return 1;
  return Math.max(0, 1 - (tMs - start) / duration);
}

function effectiveVolume(tMs: number): number {
  return volumeLevel * endScreenFadeAt(tMs);
}

function paintVolumeIcon() {
  const icon =
    volumeLevel === 0 ? "🔇" : volumeLevel < 0.5 ? "🔉" : "🔊";
  if (muteBtn) muteBtn.textContent = icon;
  el.lyricsMute.textContent = icon;
}

function applyVolume(value: number) {
  volumeLevel = Math.max(0, Math.min(1, value));
  audio.volume = effectiveVolume(currentTimeMs());
  const percent = String(Math.round(volumeLevel * 100));
  if (volumeInput) {
    volumeInput.value = percent;
    setRangeFill(volumeInput);
  }
  el.lyricsVolume.value = percent;
  setRangeFill(el.lyricsVolume);
  el.volumeValue.textContent = `${percent}%`;
  el.lyricsVolumeValue.textContent = `${percent}%`;
  if (volumeLevel > 0) lastVolume = volumeLevel;
  paintVolumeIcon();
}

function toggleMute() {
  if (volumeLevel > 0) {
    lastVolume = volumeLevel;
    applyVolume(0);
  } else {
    applyVolume(lastVolume || 1);
  }
}

volumeInput?.addEventListener("input", () => {
  applyVolume(Number(volumeInput.value) / 100);
});

muteBtn?.addEventListener("click", toggleMute);
el.lyricsVolume.addEventListener("input", () => {
  applyVolume(Number(el.lyricsVolume.value) / 100);
});
el.lyricsMute.addEventListener("click", toggleMute);
applyVolume(1);

el.lyricsScrub.addEventListener("pointerdown", () => {
  lyricsScrubbing = true;
});
window.addEventListener("pointerup", () => {
  lyricsScrubbing = false;
});
el.lyricsScrub.addEventListener("input", () => {
  seekEditor(Number(el.lyricsScrub.value));
});

// --- posición manual del logo ---------------------------------------------

const logoBtn = document.getElementById("logo-adjust") as HTMLButtonElement | null;
const logoHandle = document.getElementById("logo-handle") as HTMLDivElement | null;

let adjustingLogo = false;
let drag: { x: number; y: number; left: number; top: number } | null = null;

function currentParams(override?: { format?: string; template?: string | null }): Params {
  // Debe llevar TODOS los campos de Params: el backend rellena los que falten
  // con sus valores por defecto y los persiste en el sidecar. Enviarlo
  // parcial hacía que mover el logo restableciera estilo, paleta y subrayado.
  const format = override?.format ?? el.pFormat.value;
  const template = override ? (override.template ?? null) : el.pTemplate.value || null;
  const vertical = format === "vertical";
  const templateForDefaults = templates.find((t) => t.id === el.pTemplate.value);
  const fx = Number(el.pArtworkX.value);
  const fy = Number(el.pArtworkY.value);
  const fz = Number(el.pArtworkZoom.value);
  const stored = project?.params;
  const editorialTemplate = !!templateForDefaults?.editorial;
  const lyricColorAuto = el.pLyricColor.dataset.auto !== "0";
  const meta = readMetaScales();
  // El perfil de la familia activa se actualiza con lo que hay en pantalla
  // antes de persistir el proyecto.
  captureActiveTypeProfile();
  return {
    ficha: el.pFicha.value,
    format,
    template,
    font: el.pFont.value,
    lyric_style: el.pStyle.value,
    palette: el.pPalette.value,
    backdrop_palette: el.pBackdrop.value,
    backdrop_color: el.pBackdropColor.value,
    backdrop_glow: el.pBackdropGlow.value,
    backdrop_intensity: Number(el.pBackdropIntensity.value),
    backdrop_direction: el.pBackdropDirection.value,
    lyric_size: Number(el.pLyricSize.value),
    lyric_weight: el.pLyricWeight.value,
    lyric_color: lyricColorAuto ? "auto" : el.pLyricColor.value,
    lyric_align: el.pLyricAlign.value,
    lyric_line_height: templateForDefaults?.default_lyric_line_height ?? 1,
    lyric_lines: Number(el.pLyricLines.value),
    lyric_gap: templateForDefaults?.default_lyric_gap ?? 1,
    lyric_tracking: templateForDefaults?.default_lyric_tracking ?? -1,
    badge_path: stored?.badge_path ?? null,
    editorial_logo_path: stored?.editorial_logo_path ?? null,
    editorial_show_logo: el.pEditorialLogo.checked,
    editorial_logo_scale: Number(el.pEditorialLogoScale.value),
    editorial_logo_x: Number(el.pEditorialLogoX.value),
    editorial_logo_y: Number(el.pEditorialLogoY.value),
    logo_customized: stored?.logo_customized ?? false,
    editorial_lyric_offset: Number(el.pEditorialLyricOffset.value),
    editorial_palette: editorialChoice,
    editorial_bg: editorialChoice === "manual" ? el.pEditorialBg.value : "auto",
    editorial_support: editorialChoice === "manual" ? el.pEditorialSupport.value : "auto",
    editorial_accent: editorialChoice === "manual" ? el.pEditorialAccent.value : "auto",
    editorial_show_artist: editorialTemplate
      ? el.pEditorialArtist.checked
      : (stored?.editorial_show_artist ?? true),
    photo_text_enabled: editorialTemplate
      ? (stored?.photo_text_enabled ?? false)
      : el.pEditorialArtist.checked,
    photo_text_offset_x: Number(el.pPhotoTextX.value),
    photo_text_offset_y: Number(el.pPhotoTextY.value),
    editorial_photo_text: el.pEditorialPhoto.value.trim(),
    editorial_show_cover: el.pEditorialCover.checked,
    editorial_cover_scale: Number(el.pEditorialScale.value),
    editorial_cover_x: Number(el.pEditorialCoverX.value),
    editorial_cover_y: Number(el.pEditorialCoverY.value),
    editorial_title_scale: Number(el.pEditorialTitleScale.value),
    editorial_artist_scale: Number(el.pEditorialArtistScale.value),
    editorial_timeline_scale: Number(el.pEditorialTimelineScale.value),
    meta_group_x: Number(el.pMetaGroupX.value),
    meta_group_y: Number(el.pMetaGroupY.value),
    meta_group_scale: Number(el.pMetaGroupScale.value),
    meta_overrides: metaOverrides,
    editorial_meta_h_album: vertical
      ? (stored?.editorial_meta_h_album ?? 1)
      : meta[0],
    editorial_meta_h_label: vertical
      ? (stored?.editorial_meta_h_label ?? 1)
      : meta[1],
    editorial_meta_h_year: vertical
      ? (stored?.editorial_meta_h_year ?? 1)
      : meta[2],
    editorial_meta_v_album: vertical
      ? meta[0]
      : (stored?.editorial_meta_v_album ?? 1),
    editorial_meta_v_label: vertical
      ? meta[1]
      : (stored?.editorial_meta_v_label ?? 1),
    editorial_meta_v_year: vertical
      ? meta[2]
      : (stored?.editorial_meta_v_year ?? 1),
    underline: el.pUnderline.value,
    highlight: el.pHighlight.value,
    artwork_path: stored?.artwork_path ?? null,
    artwork_none: stored?.artwork_none ?? false,
    artwork_fit: el.pArtworkFit.value,
    // El formato visible manda: el otro conserva lo que ya tenía guardado.
    artwork_focus_x: vertical ? fx : (stored?.artwork_focus_x ?? 0.5),
    artwork_focus_y: vertical ? fy : (stored?.artwork_focus_y ?? 0.5),
    artwork_zoom: vertical ? fz : (stored?.artwork_zoom ?? 1),
    artwork_h_focus_x: vertical ? (stored?.artwork_h_focus_x ?? null) : fx,
    artwork_h_focus_y: vertical ? (stored?.artwork_h_focus_y ?? null) : fy,
    artwork_h_zoom: vertical ? (stored?.artwork_h_zoom ?? null) : fz,
    end_screen_enabled: el.pEndEnabled.checked,
    end_screen_duration: boundedNumber(el.pEndDuration, 2, 20, 6),
    tiktok_end_screen_enabled: el.pEndTiktok.checked,
    tiktok_end_screen_duration: boundedNumber(el.pEndTiktokDuration, 2, 20, 6),
    end_screen_show_subscribe_video: el.pEndSubscribe.checked,
    end_screen_message: el.pEndMessage.value.trim(),
    end_screen_cta: el.pEndCta.value.trim(),
    end_screen_show_logo: el.pEndLogo.checked,
    end_screen_show_message: el.pEndShowMessage.checked,
    end_screen_show_cta: el.pEndShowCta.checked,
    // Campos retirados de la UI: se conservan los del proyecto para no
    // perderlos al guardar un sidecar viejo.
    end_screen_show_zones: stored?.end_screen_show_zones ?? true,
    end_screen_audio_fade: el.pEndFade.checked,
    end_screen_transition: el.pEndTransition.value,
    end_screen_bg: el.pEndBg.value,
    end_screen_text: el.pEndText.value,
    end_screen_accent: el.pEndAccent.value,
    end_screen_video_label: stored?.end_screen_video_label ?? "Video recomendado",
    end_screen_playlist_label:
      stored?.end_screen_playlist_label ?? "Lista de reproducción",
    family_profiles: familyProfiles,
    clip_from: vertical ? clipInputs(format).fromS : 0,
    clip_to: vertical ? clipInputs(format).toS : null,
  };
}

function syncSharedParams(target: Params, source: Params) {
  target.artwork_path = source.artwork_path;
  target.artwork_none = source.artwork_none;
  target.artwork_fit = source.artwork_fit;
  target.badge_path = source.badge_path;
  target.editorial_logo_path = source.editorial_logo_path;
  target.font = source.font;
  target.editorial_photo_text = source.editorial_photo_text;
  target.photo_text_enabled = source.photo_text_enabled;
  target.lyric_weight = source.lyric_weight;
  target.lyric_size = source.lyric_size;
  target.lyric_color = source.lyric_color;
  target.lyric_align = source.lyric_align;
  target.lyric_lines = source.lyric_lines;
  target.meta_overrides = source.meta_overrides;
  target.family_profiles = { ...source.family_profiles };
}

/** Guarda la composición visible y sincroniza lo que pertenece a la canción. */
function captureFormatProfiles(params: Params, fps: number): FormatProfiles {
  const profiles: FormatProfiles = { ...(project?.format_profiles ?? {}) };
  profiles[params.format] = { params: { ...params }, fps };
  for (const snapshot of Object.values(profiles)) {
    syncSharedParams(snapshot.params, params);
  }
  return profiles;
}

/** Coloca el recuadro arrastrable encima del logo, en píxeles de pantalla. */
function placeHandle() {
  if (!logoHandle || !project) return;
  const img = previewContentRect();
  const frame = el.frame.getBoundingClientRect();
  if (img.width === 0) return;
  const box = project.wordmark;
  logoHandle.style.left = `${img.left - frame.left + box.x * img.width}px`;
  logoHandle.style.top = `${img.top - frame.top + box.y * img.height}px`;
  logoHandle.style.width = `${box.w * img.width}px`;
  logoHandle.style.height = `${box.h * img.height}px`;
}

logoBtn?.addEventListener("click", async () => {
  if (!project || !logoHandle) return;
  if (!adjustingLogo) {
    // Si se acaba de cambiar el formato o la plantilla, el autoguardado aún
    // puede tener la región anterior: se resuelve antes de colocar el recuadro.
    await saveNow();
  }
  adjustingLogo = !adjustingLogo;
  logoHandle.classList.toggle("hidden", !adjustingLogo);
  logoBtn.textContent = adjustingLogo ? "Terminar de ajustar" : "Ajustar logotipo…";
  if (adjustingLogo) {
    placeHandle();
    setStatus("Arrastra el recuadro sobre el logo y suéltalo. Se guarda en esta canción y formato.");
  } else {
    setStatus("Posición del logo guardada.", "ok");
  }
});

logoHandle?.addEventListener("pointerdown", (event) => {
  event.preventDefault();
  logoHandle.setPointerCapture(event.pointerId);
  drag = {
    x: event.clientX,
    y: event.clientY,
    left: parseFloat(logoHandle.style.left || "0"),
    top: parseFloat(logoHandle.style.top || "0"),
  };
});

logoHandle?.addEventListener("pointermove", (event) => {
  if (!drag || !logoHandle) return;
  logoHandle.style.left = `${drag.left + event.clientX - drag.x}px`;
  logoHandle.style.top = `${drag.top + event.clientY - drag.y}px`;
  if (!project) return;
  const img = previewContentRect();
  const frame = el.frame.getBoundingClientRect();
  if (img.width === 0) return;
  const left = parseFloat(logoHandle.style.left || "0") - (img.left - frame.left);
  const top = parseFloat(logoHandle.style.top || "0") - (img.top - frame.top);
  const center = logoCenterFromBox({
    x: left / img.width,
    y: top / img.height,
    w: project.wordmark.w,
    h: project.wordmark.h,
  });
  void requestWordmarkFrame(center.x, center.y);
});

logoHandle?.addEventListener("pointerup", async (event) => {
  if (!drag || !logoHandle || !project) return;
  logoHandle.releasePointerCapture(event.pointerId);
  drag = null;

  const img = previewContentRect();
  const frame = el.frame.getBoundingClientRect();
  const left = parseFloat(logoHandle.style.left || "0") - (img.left - frame.left);
  const top = parseFloat(logoHandle.style.top || "0") - (img.top - frame.top);
  const center = logoCenterFromBox({
    x: left / img.width,
    y: top / img.height,
    w: project.wordmark.w,
    h: project.wordmark.h,
  });

  try {
    markLogoCustomized();
    el.pEditorialLogoX.value = String(Math.max(0, Math.min(1, center.x)));
    el.pEditorialLogoY.value = String(Math.max(0, Math.min(1, center.y)));
    const ok = await saveNow();
    if (!ok) return;
    setStatus("Logo movido y guardado en esta canción y formato.", "ok");
  } catch (e) {
    setStatus(`No se pudo mover el logo: ${e}`, "error");
  }
});

window.addEventListener("resize", () => {
  fitPreviewCanvas();
  positionEndOverlay();
  if (adjustingLogo) placeHandle();
});

// --- editor de letra --------------------------------------------------------

function setLyricsStatus(text: string, kind: "info" | "error" | "ok" = "info") {
  el.lyricsStatus.textContent = text;
  el.lyricsStatus.dataset.kind = kind;
}

function currentLineIsContent(): boolean {
  const line = editorCurrent >= 0 ? editorLines[editorCurrent] : undefined;
  return line !== undefined && isContentLine(line);
}

function firstPendingIndex(): number {
  const pending = editorLines.findIndex(
    (line) => isContentLine(line) && line.start_ms === null,
  );
  if (pending >= 0) return pending;
  return editorLines.findIndex(isContentLine);
}

function nextTextIndex(from: number, step: 1 | -1): number {
  let index = from + step;
  while (index >= 0 && index < editorLines.length) {
    if (!editorLines[index].blank && editorLines[index].text.trim() !== "") {
      return index;
    }
    index += step;
  }
  return -1;
}

function nextContentIndex(from: number, step: 1 | -1): number {
  let index = from + step;
  while (index >= 0 && index < editorLines.length) {
    if (isContentLine(editorLines[index])) return index;
    index += step;
  }
  return -1;
}

function markStartAt(index: number, advance = true) {
  const line = editorLines[index];
  if (!line || !isContentLine(line)) return;
  const at = Math.round(editorTimeMs());
  line.start_ms = at;
  if (line.end_ms !== null && line.end_ms <= at) line.end_ms = null;
  markHistory.push({ kind: "mark", index, field: "start" });
  editorCurrent = advance ? nextContentIndex(index, 1) : index;
  if (editorCurrent < 0) editorCurrent = index;
  renderEditorLines();
  updateLyricsAvailability();
  setLyricsStatus(`Inicio marcado en ${mmssPrecise(at)}.`, "ok");
  markLyricsDirty();
}

function markEndAt(index: number, advance = true) {
  const line = editorLines[index];
  if (!line || !isContentLine(line)) return;
  const at = Math.round(editorTimeMs());
  if (line.start_ms !== null && at <= line.start_ms) {
    setLyricsStatus("El fin debe ser posterior al inicio.", "error");
    return;
  }
  line.end_ms = at;
  markHistory.push({ kind: "mark", index, field: "end" });
  if (advance) {
    // El foco pasa a la línea siguiente para seguir marcando sin tocar el ratón.
    const next = nextContentIndex(index, 1);
    editorCurrent = next >= 0 ? next : index;
  } else {
    editorCurrent = index;
  }
  renderEditorLines();
  setLyricsStatus(`Fin marcado en ${mmssPrecise(at)}.`, "ok");
  markLyricsDirty();
}

function renderCloseGapsPreview(plan: GapPlan) {
  const starts = plan.changes.filter((change) => change.target === "start").length;
  const ends = plan.changes.length - starts;
  el.closeGapsSummary.textContent =
    starts === 0 && ends === 0
      ? "No hay cambios automáticos que aplicar."
      : `Se aplicarán ${starts} ${starts === 1 ? "inicio" : "inicios"} y ${ends} ${ends === 1 ? "final estirado" : "finales estirados"}.`;
  el.closeGapsList.replaceChildren();
  for (const change of plan.changes) {
    const line = plan.lines[change.index];
    const row = document.createElement("div");
    row.className = "close-gaps-row";
    const number = document.createElement("span");
    number.className = "close-gaps-num";
    number.textContent = `#${change.index + 1}`;
    const text = document.createElement("span");
    text.className = "close-gaps-text";
    text.textContent = truncateLine(line?.text ?? "");
    const kind = document.createElement("span");
    kind.className = "close-gaps-kind";
    kind.textContent = change.target === "start" ? "Inicio" : "Final";
    const values = document.createElement("span");
    values.className = "close-gaps-values mono";
    const from = change.from === null ? "—" : mmssPrecise(change.from);
    values.textContent = `${from} → ${mmssPrecise(change.to)}`;
    row.append(number, text, kind, values);
    el.closeGapsList.appendChild(row);
  }
  const large = plan.large_gaps
    .map((index) => `#${index + 1} «${truncateLine(plan.lines[index]?.text ?? "", 32)}»`)
    .join(" · ");
  el.closeGapsLarge.textContent = large
    ? `Huecos grandes sin tocar: ${large}.`
    : "";
  el.closeGapsLarge.classList.toggle("hidden", large === "");
  const unresolved = plan.unresolved
    .map((index) => `#${index + 1} «${truncateLine(plan.lines[index]?.text ?? "", 32)}»`)
    .join(" · ");
  el.closeGapsUnresolved.textContent = unresolved
    ? `Seguirán con final pero sin inicio: ${unresolved}.`
    : "";
  el.closeGapsUnresolved.classList.toggle("hidden", unresolved === "");
  el.closeGapsApply.disabled = plan.changes.length === 0;
}

async function openCloseGapsPreview() {
  if (!project) return;
  if (linesSyncPending) {
    const ok = await flushLinesSync();
    if (!ok) {
      setLyricsStatus(
        "Espera a que termine de leerse la letra y vuelve a intentar.",
        "info",
      );
      return;
    }
  }
  try {
    const plan = await invoke<GapPlan>("plan_close_gaps", {
      lines: editorLines.map((line) => ({ ...line })),
    });
    if (plan.changes.length === 0 && plan.unresolved.length === 0) {
      setLyricsStatus("No hay huecos que cerrar.", "info");
      return;
    }
    pendingGapPlan = plan;
    renderCloseGapsPreview(plan);
    gapReturnFocus = document.activeElement as HTMLElement | null;
    el.closeGapsModal.classList.remove("hidden");
    el.closeGapsCancel.focus();
  } catch (e) {
    setLyricsStatus(`No se pudo calcular el cierre: ${e}`, "error");
  }
}

function closeCloseGapsPreview() {
  el.closeGapsModal.classList.add("hidden");
  pendingGapPlan = null;
  gapReturnFocus?.focus();
  gapReturnFocus = null;
}

function applyCloseGaps() {
  const plan = pendingGapPlan;
  if (!plan) return;
  markHistory.push({
    kind: "snapshot",
    lines: editorLines.map((line) => ({ ...line })),
  });
  editorLines = plan.lines.map((line) => ({ ...line }));
  editorCurrent = firstPendingIndex();
  el.lyricsTextarea.value = plainTextFromLines(editorLines);
  closeCloseGapsPreview();
  renderEditorLines();
  updateLyricsAvailability();
  const starts = plan.changes.filter((change) => change.target === "start").length;
  const ends = plan.changes.length - starts;
  setLyricsStatus(
    `Cierre aplicado: ${starts} ${starts === 1 ? "inicio" : "inicios"} y ${ends} ${ends === 1 ? "final" : "finales"}.`,
    "ok",
  );
  markLyricsDirty();
}

el.lyricsCloseGaps.addEventListener("click", () => void openCloseGapsPreview());
el.closeGapsCancel.addEventListener("click", () => closeCloseGapsPreview());
el.closeGapsApply.addEventListener("click", () => applyCloseGaps());

async function splitLineAt(index: number) {
  const line = editorLines[index];
  if (!line || line.blank) return;
  try {
    const parts = await invoke<[string, string] | null>("split_line_text", {
      text: line.text,
    });
    if (!parts) {
      setLyricsStatus("La línea es demasiado corta para dividirla.", "info");
      return;
    }
    const [first, second] = parts;
    editorLines.splice(
      index,
      1,
      {
        text: first,
        start_ms: line.start_ms,
        end_ms: null,
        effective_end_ms: null,
        blank: false,
      },
      {
        text: second,
        start_ms: null,
        end_ms: line.end_ms,
        effective_end_ms: null,
        blank: false,
      },
    );
    editorCurrent = index + 1;
    markHistory = [];
    el.lyricsTextarea.value = plainTextFromLines(editorLines);
    renderEditorLines();
    markLyricsDirty();
    setLyricsStatus("Línea dividida. Marca el inicio de la segunda.", "ok");
  } catch (e) {
    setLyricsStatus(`No se pudo dividir: ${e}`, "error");
  }
}

function insertNoteAt(index: number) {
  const line = editorLines[index];
  if (!line || !line.blank || isNoteLine(line)) return;
  markHistory.push({
    kind: "snapshot",
    lines: editorLines.map((item) => ({ ...item })),
  });
  // La misma fila pasa a ser nota y sigue siendo la frontera de estrofa:
  // no se agrega ni se quita ninguna línea.
  editorLines.splice(index, 1, {
    text: "♪",
    start_ms: null,
    end_ms: null,
    effective_end_ms: null,
    blank: true,
  });
  editorCurrent = index;
  el.lyricsTextarea.value = plainTextFromLines(editorLines);
  renderEditorLines();
  updateLyricsAvailability();
  markLyricsDirty();
  setLyricsStatus("Nota instrumental creada. Marca su inicio o final.", "ok");
}

function mergeWithNext(index: number) {
  const next = nextTextIndex(index, 1);
  if (next < 0) {
    setLyricsStatus("No hay una línea siguiente para unir.", "info");
    return;
  }
  const line = editorLines[index];
  const other = editorLines[next];
  line.text = `${line.text.trim()} ${other.text.trim()}`.trim();
  line.end_ms = other.end_ms ?? null;
  if (line.start_ms === null) line.start_ms = other.start_ms;
  editorLines.splice(next, 1);
  editorCurrent = index;
  markHistory = [];
  el.lyricsTextarea.value = plainTextFromLines(editorLines);
  renderEditorLines();
  markLyricsDirty();
  setLyricsStatus("Líneas unidas.", "ok");
}

function updateLyricsAvailability() {
  el.lyricsSourceLabel.textContent =
    !editorHasTag && !editorHasManual
      ? "Sin letra"
      : editorSource === "manual"
        ? "Letra manual"
        : "Letra del audio";
  el.lyricsUseTag.disabled = !editorHasTag || editorSource === "tag";
  el.lyricsUseManual.disabled = !editorHasManual || editorSource === "manual";
  el.lyricsMark.disabled = !project || !currentLineIsContent();
  el.lyricsMarkEnd.disabled = !project || !currentLineIsContent();
  const hasText = editorLines.some(isContentLine);
  el.lyricsCloseGaps.disabled = !project || !hasText;
  el.lyricsUndo.disabled = markHistory.length === 0;
  el.lyricsExport.disabled = !hasText;
  el.lyricsToAudio.disabled =
    !project ||
    !editorLines.some((line) => isContentLine(line) && line.start_ms !== null);
  el.lyricsAdd.disabled = !project;
  el.lyricsSave.disabled = !project;
  const hasTimedLyrics = editorLines.some(
    (line) => line.start_ms !== null || line.end_ms !== null,
  );
  el.lyricsClearTimes.disabled = !project || (!hasTimedLyrics && !editorHasTag);
  el.lyricsRestoreBackup.disabled = !project;
  el.lyricsScrub.disabled = !project;
  el.lyricsVolume.disabled = !project;
  el.lyricsStop.disabled = !project;
}

function autoEndAt(index: number): number | null {
  const line = editorLines[index];
  if (!line || line.start_ms === null) return null;
  for (let i = index + 1; i < editorLines.length; i += 1) {
    const next = editorLines[i];
    if (isContentLine(next) && next.start_ms !== null) {
      return Math.max(line.start_ms + 1, next.start_ms - 40);
    }
  }
  return null;
}

function updateLyricsHint() {
  if (editorLines.length === 0) {
    el.lyricsHint.textContent = "Escribe o pega la letra para empezar.";
    return;
  }
  if (editorCurrent < 0) {
    el.lyricsHint.textContent =
      "Todas las líneas están marcadas. Puedes ajustar un tiempo o elegir otra línea.";
    return;
  }
  const line = editorLines[editorCurrent];
  el.lyricsHint.textContent = `Siguiente: «${line?.text ?? ""}»`;
}

function buildLineActions(
  line: EditorLine,
  index: number,
  textTools: boolean,
): HTMLDivElement {
  const actions = document.createElement("div");
  actions.className = "lyric-actions";

  const button = (
    text: string,
    title: string,
    onClick: () => void,
    disabled = false,
  ) => {
    const element = document.createElement("button");
    element.type = "button";
    element.textContent = text;
    element.title = title;
    element.disabled = disabled;
    element.addEventListener("click", onClick);
    return element;
  };

  const seek = button(
    "▶",
    "Ir a este tiempo",
    () => {
      editorCurrent = index;
      if (line.start_ms !== null) seekEditor(line.start_ms);
      renderEditorLines();
    },
    line.start_ms === null,
  );

  const earlier = button(
    "−50",
    "Adelantar 50 ms",
    () => {
      if (line.start_ms === null) return;
      line.start_ms = Math.max(0, line.start_ms - 50);
      editorCurrent = index;
      renderEditorLines();
      markLyricsDirty();
    },
    line.start_ms === null,
  );

  const later = button(
    "+50",
    "Atrasar 50 ms",
    () => {
      if (line.start_ms === null) return;
      const limit = project?.duration_ms ?? line.start_ms + 50;
      line.start_ms = Math.min(limit, line.start_ms + 50);
      editorCurrent = index;
      renderEditorLines();
      markLyricsDirty();
    },
    line.start_ms === null,
  );

  const start = button("Inicio", "Marcar el inicio de esta línea en el segundo actual", () =>
    markStartAt(index, false),
  );
  const end = button("Final", "Marcar el final de esta línea en el segundo actual", () =>
    markEndAt(index, false),
  );

  const auto = button(
    "Auto",
    "Quitar el fin manual y usar el automático",
    () => {
      line.end_ms = null;
      editorCurrent = index;
      renderEditorLines();
      markLyricsDirty();
    },
    line.end_ms === null,
  );

  actions.append(seek, earlier, later, start, end, auto);

  if (textTools) {
    actions.append(
      button("÷", "Dividir la línea en dos", () => void splitLineAt(index)),
      button("∪", "Unir con la línea siguiente", () => mergeWithNext(index)),
    );
  }

  if (isNoteLine(line)) {
    actions.appendChild(
      button("✕", "Quitar la nota y dejar el separador", () => {
        editorLines[index] = {
          text: "",
          start_ms: null,
          end_ms: null,
          effective_end_ms: null,
          blank: true,
        };
        editorCurrent = index;
        el.lyricsTextarea.value = plainTextFromLines(editorLines);
        renderEditorLines();
        markLyricsDirty();
      }),
    );
  } else {
    actions.appendChild(
      button("✕", "Eliminar esta línea", () => {
        editorLines.splice(index, 1);
        editorCurrent = firstPendingIndex();
        markHistory = [];
        el.lyricsTextarea.value = plainTextFromLines(editorLines);
        renderEditorLines();
        markLyricsDirty();
      }),
    );
  }

  return actions;
}

function renderEditorLines() {
  el.lyricsLines.replaceChildren();
  if (editorLines.length === 0) {
    const empty = document.createElement("p");
    empty.className = "note";
    empty.textContent =
      "Todavía no hay líneas. Escribe o pega la letra a la izquierda.";
    el.lyricsLines.appendChild(empty);
    updateLyricsHint();
    updateLyricsAvailability();
    return;
  }

  editorLines.forEach((line, index) => {
    const row = document.createElement("div");
    row.className = "lyric-row";
    if (line.blank) row.classList.add("blank");
    if (index === editorCurrent) row.classList.add("current");

    const time = document.createElement("span");
    time.className = "lyric-time";
    if (!isContentLine(line)) {
      time.textContent = "—";
    } else {
      const start = document.createElement("span");
      start.textContent =
        line.start_ms === null ? "Inicio —" : `Inicio ${mmssPrecise(line.start_ms)}`;
      const end = document.createElement("span");
      const manual = line.end_ms !== null;
      const effective = manual
        ? line.end_ms
        : (autoEndAt(index) ?? line.effective_end_ms ?? null);
      end.className = `end ${manual ? "manual" : "auto"}`;
      end.textContent =
        effective === null ? "Fin —" : `Fin ${mmssPrecise(effective)}`;
      end.title = manual ? "Fin manual" : "Fin automático";
      time.append(start, end);
    }

    if (line.blank) {
      const label = document.createElement("em");
      if (isNoteLine(line)) {
        label.textContent = "♪ nota instrumental · separador";
        row.classList.add("note");
        row.append(time, label, buildLineActions(line, index, false));
        row.addEventListener("click", (event) => {
          const target = event.target as HTMLElement;
          if (target.tagName === "BUTTON") return;
          editorCurrent = index;
          renderEditorLines();
        });
      } else {
        label.textContent = "separador / línea vacía";
        const actions = document.createElement("div");
        actions.className = "lyric-actions";
        const note = document.createElement("button");
        note.type = "button";
        note.textContent = "♪ Nota";
        note.title = "Convertir este espacio en una nota instrumental";
        note.setAttribute("aria-label", "Insertar nota instrumental en este espacio");
        note.addEventListener("click", () => insertNoteAt(index));
        const remove = document.createElement("button");
        remove.type = "button";
        remove.textContent = "✕";
        remove.title = "Eliminar esta línea";
        remove.addEventListener("click", () => {
          editorLines.splice(index, 1);
          editorCurrent = firstPendingIndex();
          markHistory = [];
          el.lyricsTextarea.value = plainTextFromLines(editorLines);
          renderEditorLines();
          markLyricsDirty();
        });
        actions.append(note, remove);
        row.append(time, label, actions);
      }
      el.lyricsLines.appendChild(row);
      return;
    }

    const input = document.createElement("input");
    input.className = "lyric-text";
    input.value = line.text;
    input.setAttribute("aria-label", `Texto de la línea ${index + 1}`);
    input.addEventListener("input", () => {
      line.text = input.value;
      el.lyricsTextarea.value = plainTextFromLines(editorLines);
      updateLyricsHint();
      markLyricsDirty();
    });

    row.append(time, input, buildLineActions(line, index, true));
    row.addEventListener("click", (event) => {
      const target = event.target as HTMLElement;
      if (target.tagName === "INPUT" || target.tagName === "BUTTON") return;
      editorCurrent = index;
      renderEditorLines();
    });
    el.lyricsLines.appendChild(row);
  });

  const current = el.lyricsLines.querySelector<HTMLElement>(".lyric-row.current");
  current?.scrollIntoView({ block: "nearest" });
  updateLyricsHint();
  updateLyricsAvailability();
}

function editorTimeMs(): number {
  if (!audio.paused && audio.readyState >= 2) return audio.currentTime * 1000;
  return Number(el.scrub.value);
}

function seekEditor(ms: number) {
  if (!project) return;
  const t = Math.max(0, Math.min(project.duration_ms, ms));
  audio.currentTime = t / 1000;
  el.scrub.value = String(Math.round(t));
  if (playing) {
    clockBaseMs = t;
    clockStart = performance.now();
  }
  updateTime(t);
  el.lyricsTime.textContent = mmssPrecise(t);
  void requestFrame(t, true);
}

function applyLyricsState(state: LyricsState, resetText = true) {
  if (linesSyncTimer !== null) {
    window.clearTimeout(linesSyncTimer);
    linesSyncTimer = null;
  }
  linesSyncPending = false;
  linesSyncToken += 1;
  lyricsRevision += 1;
  editorLines = state.lines.map((line) => ({
    ...line,
    start_ms: line.start_ms !== null && line.start_ms >= 0 ? line.start_ms : null,
    end_ms: line.end_ms !== null && line.end_ms >= 0 ? line.end_ms : null,
  }));
  editorSource = state.source;
  editorHasTag = state.has_tag;
  editorHasManual = state.has_manual;
  editorCurrent = firstPendingIndex();
  markHistory = [];
  if (resetText) el.lyricsTextarea.value = plainTextFromLines(editorLines);
  if (project) {
    project.has_lyrics = state.verses > 0;
    project.synced = state.synced;
    project.stanzas = state.stanzas;
    project.lyrics_source = state.source;
  }
  updateExportEnabled();
  renderEditorLines();
  updateLyricsAvailability();
}

function needsLyricsSave(): boolean {
  return lyricsDirty || linesSyncPending;
}

/** Marca la letra como pendiente. Nada se persiste hasta pulsar «Guardar». */
function markLyricsDirty() {
  if (!project) return;
  lyricsDirty = true;
  lyricsRevision += 1;
  el.lyricsEditStatus.textContent = "Cambios sin guardar.";
}

async function saveLyricsNow(): Promise<void> {
  if (linesSyncPending) await flushLinesSync();
  const current = project;
  if (!current) return;
  // Si el texto aún no se pudo convertir, no se guardan líneas viejas.
  if (linesSyncPending) return;
  const revision = lyricsRevision;
  const snapshot = editorLines.map((line) => ({ ...line }));
  const task = lyricsSaveChain.then(async () => {
    try {
      const state = await invoke<LyricsState>("apply_manual_lyrics", {
        lines: snapshot,
      });
      const sameRevision = lyricsRevision === revision && !linesSyncPending;
      editorSource = state.source;
      editorHasTag = state.has_tag;
      editorHasManual = state.has_manual;
      current.has_lyrics = state.verses > 0;
      current.synced = state.synced;
      current.stanzas = state.stanzas;
      current.lyrics_source = state.source;
      // Si se vació la letra manual, el backend cae a la del tag: mostrarla.
      if (
        sameRevision &&
        !snapshot.some(isContentLine) &&
        state.lines.length > 0
      ) {
        editorLines = state.lines.map((line) => ({
          ...line,
          start_ms:
            line.start_ms !== null && line.start_ms >= 0 ? line.start_ms : null,
          end_ms: line.end_ms !== null && line.end_ms >= 0 ? line.end_ms : null,
        }));
        editorCurrent = firstPendingIndex();
        el.lyricsTextarea.value = plainTextFromLines(editorLines);
        renderEditorLines();
      }
      updateLyricsAvailability();
      updateExportEnabled();
      await requestFrame(Number(el.scrub.value), true);
      const stillSame = lyricsRevision === revision && !linesSyncPending;
      if (stillSame) {
        lyricsDirty = false;
        el.lyricsEditStatus.textContent = "Guardado.";
        setLyricsStatus("Letra guardada.", "ok");
      } else {
        // Hubo ediciones durante el guardado: quedan pendientes y no se pisa
        // el aviso de cambios sin guardar.
        lyricsDirty = true;
        el.lyricsEditStatus.textContent = "Cambios sin guardar.";
        setLyricsStatus(
          "Letra guardada; hay cambios más recientes sin guardar.",
          "info",
        );
      }
    } catch (e) {
      lyricsDirty = true;
      el.lyricsEditStatus.textContent = "Sin guardar.";
      setLyricsStatus(`No se pudo guardar la letra: ${e}`, "error");
    }
  });
  lyricsSaveChain = task;
  return task;
}

type TextSyncResult = { lines: number; timed: number };

/**
 * Convierte el texto del panel izquierdo en líneas del panel derecho.
 *
 * Conserva los tiempos de las líneas cuyo texto no cambió. La versión
 * automática no reescribe el textarea ni salta de línea: el cursor del usuario
 * se queda donde está.
 */
async function applyTextToLines(opts: {
  rewriteTextarea: boolean;
  keepCurrent: boolean;
}): Promise<TextSyncResult | null> {
  if (linesSyncTimer !== null) {
    window.clearTimeout(linesSyncTimer);
    linesSyncTimer = null;
  }
  const text = el.lyricsTextarea.value;
  const token = ++linesSyncToken;
  const parsed = await invoke<EditorLine[]>("parse_lyrics_text", { text });
  // Si el usuario siguió escribiendo mientras se leía, manda el texto nuevo.
  if (token !== linesSyncToken || el.lyricsTextarea.value !== text) return null;

  const previous = new Map<
    string,
    { start: number | null; end: number | null }[]
  >();
  for (const line of editorLines) {
    if (!isContentLine(line)) continue;
    const queue = previous.get(line.text) ?? [];
    queue.push({ start: line.start_ms, end: line.end_ms });
    previous.set(line.text, queue);
  }
  editorLines = parsed.map((line) => {
    if (!isContentLine(line)) return { ...line };
    const old = previous.get(line.text)?.shift();
    return {
      ...line,
      start_ms: line.start_ms ?? old?.start ?? null,
      end_ms: line.end_ms ?? old?.end ?? null,
    };
  });

  const keepCurrent =
    opts.keepCurrent &&
    editorCurrent >= 0 &&
    editorCurrent < editorLines.length &&
    isContentLine(editorLines[editorCurrent]);
  if (!keepCurrent) editorCurrent = firstPendingIndex();
  markHistory = [];
  linesSyncPending = false;
  if (opts.rewriteTextarea) {
    el.lyricsTextarea.value = plainTextFromLines(editorLines);
  }
  renderEditorLines();
  updateLyricsAvailability();

  const lines = editorLines.filter(isContentLine).length;
  const timed = editorLines.filter(
    (line) => isContentLine(line) && line.start_ms !== null,
  ).length;
  return { lines, timed };
}

/** Vuelca ya mismo el texto pendiente, sin pasar por el temporizador. */
async function flushLinesSync(): Promise<boolean> {
  if (linesSyncTimer !== null) {
    window.clearTimeout(linesSyncTimer);
    linesSyncTimer = null;
  }
  let ok = true;
  try {
    await applyTextToLines({ rewriteTextarea: false, keepCurrent: true });
  } catch (e) {
    ok = false;
    setLyricsStatus(`No se pudieron leer las líneas: ${e}`, "error");
  }
  // Si el texto cambió durante la lectura, queda pendiente: se reintenta.
  if (linesSyncPending) {
    scheduleLinesSync();
    return false;
  }
  return ok;
}

function scheduleLinesSync() {
  linesSyncPending = true;
  lyricsRevision += 1;
  if (linesSyncTimer !== null) window.clearTimeout(linesSyncTimer);
  // Un vaciado puede ser el paso previo a pegar otra letra: se espera algo
  // más para no borrar el panel derecho a mitad del reemplazo.
  const delay = el.lyricsTextarea.value.trim() === "" ? 900 : 350;
  linesSyncTimer = window.setTimeout(() => {
    linesSyncTimer = null;
    void autoSyncLines();
  }, delay);
}

async function autoSyncLines() {
  if (!project) return;
  try {
    const result = await applyTextToLines({
      rewriteTextarea: false,
      keepCurrent: true,
    });
    if (!result) return;
    if (result.lines === 0) {
      // No se guarda solo: el usuario puede estar reemplazando la letra.
      lyricsDirty = true;
      lyricsRevision += 1;
      el.lyricsEditStatus.textContent = "Cambios sin guardar.";
      setLyricsStatus(
        "La letra está vacía. Pulsa «Guardar» para confirmarlo.",
        "info",
      );
      return;
    }
    markLyricsDirty();
    setLyricsStatus(
      `${result.lines} líneas listas; marca el inicio de la primera.`,
      "ok",
    );
  } catch (e) {
    setLyricsStatus(`No se pudieron leer las líneas: ${e}`, "error");
  }
}

async function prepareLyrics() {
  setLyricsStatus("Leyendo líneas…");
  try {
    const result = await applyTextToLines({
      rewriteTextarea: true,
      keepCurrent: false,
    });
    if (!result) {
      setLyricsStatus(
        "El texto cambió durante la lectura; vuelve a pulsar «Preparar líneas».",
        "info",
      );
      return;
    }
    setLyricsStatus(`${result.lines} líneas, ${result.timed} con tiempo.`, "ok");
    markLyricsDirty();
  } catch (e) {
    setLyricsStatus(`No se pudieron preparar las líneas: ${e}`, "error");
  }
}

/** Elemento que abrió el editor: recupera el foco al cerrar. */
let lyricsReturnFocus: HTMLElement | null = null;

/** Bloquea el fondo mientras el modal está abierto (`inert` en las zonas fijas). */
function setBackgroundInert(on: boolean) {
  for (const selector of [".topbar", ".workspace", ".exportbar"]) {
    const node = document.querySelector<HTMLElement>(selector);
    if (!node) continue;
    if (on) node.setAttribute("inert", "");
    else node.removeAttribute("inert");
  }
}

async function openLyricsEditor() {
  if (!project) return;
  lyricsReturnFocus =
    document.activeElement instanceof HTMLElement ? document.activeElement : null;
  el.lyricsModal.classList.remove("hidden");
  setBackgroundInert(true);
  setLyricsStatus("Cargando letra…");
  el.lyricsEditStatus.textContent = "";
  try {
    const state = await invoke<LyricsState>("lyrics_state");
    lyricsDirty = false;
    applyLyricsState(state);
    setLyricsStatus(
      state.verses === 0
        ? "Pega la letra y prepara las líneas."
        : `${state.verses} versos, ${state.synced} con tiempo.`,
      "info",
    );
  } catch (e) {
    setLyricsStatus(`No se pudo cargar la letra: ${e}`, "error");
  }

  if (project) {
    el.lyricsScrub.max = String(project.duration_ms);
    el.lyricsScrub.value = el.scrub.value;
  }
  el.lyricsVolume.value = String(Math.round(volumeLevel * 100));
  paintVolumeIcon();
  el.lyricsPlay.textContent = playing ? "❚❚" : "▶";

  if (lyricsClock !== null) window.clearInterval(lyricsClock);
  lyricsClock = window.setInterval(() => {
    const t = editorTimeMs();
    el.lyricsTime.textContent = mmssPrecise(t);
    if (!lyricsScrubbing) {
      el.lyricsScrub.value = String(Math.round(t));
      setRangeFill(el.lyricsScrub);
    }
    el.lyricsPlay.textContent = playing ? "❚❚" : "▶";
  }, 100);

  if (el.lyricsTextarea.value.trim() === "") el.lyricsTextarea.focus();
  else el.lyricsMark.focus();
}

async function closeLyricsEditorNow() {
  if (lyricsClock !== null) {
    window.clearInterval(lyricsClock);
    lyricsClock = null;
  }
  el.lyricsUnsavedModal.classList.add("hidden");
  el.lyricsModal.classList.add("hidden");
  setBackgroundInert(false);
  await requestFrame(Number(el.scrub.value), true);
  lyricsReturnFocus?.focus();
  lyricsReturnFocus = null;
}

async function discardLyricsChanges(): Promise<boolean> {
  try {
    const state = await invoke<LyricsState>("lyrics_state");
    lyricsDirty = false;
    applyLyricsState(state);
    return true;
  } catch (e) {
    setLyricsStatus(`No se pudieron descartar los cambios: ${e}`, "error");
    return false;
  }
}

function requestCloseLyricsEditor() {
  if (!needsLyricsSave()) {
    void closeLyricsEditorNow();
    return;
  }
  el.lyricsUnsavedModal.classList.remove("hidden");
  el.lyricsUnsavedCancel.focus();
}

function cancelUnsavedClose() {
  el.lyricsUnsavedModal.classList.add("hidden");
  el.lyricsClose.focus();
}

async function saveAndCloseLyrics() {
  el.lyricsUnsavedModal.classList.add("hidden");
  await saveLyricsNow();
  if (needsLyricsSave()) return;
  await closeLyricsEditorNow();
}

async function discardAndCloseLyrics() {
  el.lyricsUnsavedModal.classList.add("hidden");
  if (!(await discardLyricsChanges())) return;
  await closeLyricsEditorNow();
}

el.lyricsOpen.addEventListener("click", () => void openLyricsEditor());
el.lyricsClose.addEventListener("click", () => requestCloseLyricsEditor());
el.lyricsUnsavedCancel.addEventListener("click", cancelUnsavedClose);
el.lyricsUnsavedSave.addEventListener("click", () => void saveAndCloseLyrics());
el.lyricsUnsavedDiscard.addEventListener("click", () => void discardAndCloseLyrics());
el.lyricsSave.addEventListener("click", () => void saveLyricsNow());
el.lyricsPrepare.addEventListener("click", () => void prepareLyrics());
// Escribir o pegar en el panel izquierdo crea las líneas del panel derecho,
// conservando los tiempos de las líneas cuyo texto no cambió.
el.lyricsTextarea.addEventListener("input", () => {
  el.lyricsEditStatus.textContent = "Cambios sin guardar.";
  scheduleLinesSync();
});

el.lyricsLoad.addEventListener("click", async () => {
  let path: unknown;
  try {
    path = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "Letra LRC", extensions: ["lrc", "txt"] }],
    });
  } catch (e) {
    setLyricsStatus(`No se pudo abrir el diálogo: ${e}`, "error");
    return;
  }
  if (typeof path !== "string") return;
  try {
    el.lyricsTextarea.value = await invoke<string>("read_lrc_file", { path });
    await prepareLyrics();
  } catch (e) {
    setLyricsStatus(`No se pudo leer el LRC: ${e}`, "error");
  }
});

el.lyricsExport.addEventListener("click", async () => {
  if (!project) return;
  if (needsLyricsSave()) await saveLyricsNow();
  if (needsLyricsSave()) return;
  const base = (project.meta.title ?? project.title ?? "letra").replace(
    /[\\/:*?"<>|]/g,
    "_",
  );
  let path: string | null = null;
  try {
    path = await save({
      defaultPath: `${base}.lrc`,
      filters: [{ name: "Letra LRC", extensions: ["lrc"] }],
    });
  } catch (e) {
    setLyricsStatus(`No se pudo abrir el diálogo: ${e}`, "error");
    return;
  }
  if (!path) return;
  try {
    await invoke("export_lrc", { path });
    setLyricsStatus(`LRC exportado en ${path}.`, "ok");
  } catch (e) {
    setLyricsStatus(`No se pudo exportar: ${e}`, "error");
  }
});

el.lyricsToAudio.addEventListener("click", async () => {
  if (!project) return;
  if (needsLyricsSave()) await saveLyricsNow();
  if (needsLyricsSave()) return;

  let confirmed = false;
  try {
    confirmed = await confirmDialog(
      "Se escribirán la letra y los tiempos en los metadatos del archivo de audio. " +
        "Antes se guardará una copia de respaldo junto al archivo. " +
        "Si el formato no admite estos campos, no se modificará.",
      {
        title: "Guardar letra en el audio",
        kind: "warning",
        okLabel: "Escribir en el audio",
        cancelLabel: "Cancelar",
      },
    );
  } catch (e) {
    setLyricsStatus(`No se pudo pedir confirmación: ${e}`, "error");
    return;
  }
  if (!confirmed) return;

  const position = Number(el.scrub.value);
  stopPlayback();
  // Liberar el archivo para que Windows permita reescribir los tags.
  audio.removeAttribute("src");
  audio.load();
  setLyricsStatus("Escribiendo metadatos en el audio…");

  try {
    const result = await invoke<TagSaveResult>("write_audio_tags");
    applyLyricsState(result.state);
    const warningNote =
      result.warnings.length > 0 ? ` Avisos: ${result.warnings.join("; ")}.` : "";
    if (await reloadAudioSource(position)) {
      await requestFrame(position, true);
      const message = `Letra guardada en el audio. Respaldo: ${result.backup}.${warningNote}`;
      const kind = result.warnings.length > 0 ? "info" : "ok";
      setLyricsStatus(message, kind);
      if (result.warnings.length > 0) setStatus(message, "info");
    } else {
      const message =
        `Se escribieron los tags, pero el audio no se pudo recargar. ` +
        `Cierra y vuelve a abrir la canción. Respaldo: ${result.backup}.${warningNote}`;
      setLyricsStatus(message, "error");
      setStatus(message, "error");
    }
  } catch (e) {
    await reloadAudioSource(position);
    setLyricsStatus(`No se pudo escribir en el audio: ${e}`, "error");
  }
});

el.lyricsRestoreBackup.addEventListener("click", async () => {
  if (!project) return;
  let confirmed = false;
  try {
    confirmed = await confirmDialog(
      "Se reemplaza el audio actual por su respaldo («.kumbia-bak»), guardado antes de la " +
        "última escritura de letra en el audio.\n\n" +
        "La letra guardada en el audio vuelve al estado del respaldo. Los cambios sin guardar " +
        "del editor se descartan. El archivo de respaldo se conserva.",
      {
        title: "Restaurar respaldo del audio",
        kind: "warning",
        okLabel: "Restaurar respaldo",
        cancelLabel: "Cancelar",
      },
    );
  } catch (e) {
    setLyricsStatus(`No se pudo pedir confirmación: ${e}`, "error");
    return;
  }
  if (!confirmed) return;

  const path = project.path;
  const position = Number(el.scrub.value);
  if (saving !== null || queuedSave !== null || saveInFlight) {
    if (!(await flushSave())) return;
  }
  stopPlayback();
  // Liberar el archivo para que Windows permita reemplazarlo.
  audio.removeAttribute("src");
  audio.load();
  setLyricsStatus("Restaurando el respaldo del audio.");
  try {
    await invoke("restore_audio_backup");
    // Recarga completa: la sesión se reconstruye desde el audio restaurado.
    if (!(await openAudioFile(path))) {
      setLyricsStatus(
        "El audio se restauró, pero no se pudo volver a abrir la canción. Ciérrala y ábrela de nuevo.",
        "error",
      );
      return;
    }
    const state = await invoke<LyricsState>("lyrics_state");
    lyricsDirty = false;
    applyLyricsState(state);
    setLyricsStatus("Audio restaurado desde el respaldo.", "ok");
  } catch (e) {
    await reloadAudioSource(position);
    setLyricsStatus(`No se pudo restaurar el respaldo: ${e}`, "error");
  }
});

el.lyricsClearTimes.addEventListener("click", async () => {
  if (!project) return;
  let confirmed = false;
  try {
    confirmed = await confirmDialog(
      "Se quitarán todos los tiempos de la letra activa. " +
        "Si el audio tiene marcas de tiempo en sus tags, también se borrarán. " +
        "El texto, los separadores y el resto de los metadatos no se modifican. " +
        "La copia de letra que no esté activa no se toca. " +
        "Si se modifica el audio, antes se guardará una copia de respaldo junto al archivo.",
      {
        title: "Borrar tiempos de la letra",
        kind: "warning",
        okLabel: "Borrar tiempos",
        cancelLabel: "Cancelar",
      },
    );
  } catch (e) {
    setLyricsStatus(`No se pudo pedir confirmación: ${e}`, "error");
    return;
  }
  if (!confirmed) return;

  // «Borrar tiempos» actúa sobre la letra activa. Si hay texto o marcas sin
  // guardar, primero se persiste: si no, el backend limpiaría los tiempos de la
  // copia vieja y devolvería la letra vacía, borrando lo que se ve en pantalla.
  if (needsLyricsSave()) await saveLyricsNow();
  if (needsLyricsSave()) return;

  const position = Number(el.scrub.value);
  stopPlayback();
  // Liberar el archivo para que Windows permita reescribir los tags.
  audio.removeAttribute("src");
  audio.load();
  setLyricsStatus("Borrando los tiempos de la letra…");

  try {
    const result = await invoke<TagSaveResult>("clear_lyrics_timestamps");
    applyLyricsState(result.state);
    const warningNote =
      result.warnings.length > 0 ? ` Avisos: ${result.warnings.join("; ")}.` : "";
    if (await reloadAudioSource(position)) {
      await requestFrame(position, true);
      const message =
        (result.audio_changed
          ? `Tiempos borrados de la letra y del audio. Respaldo: ${result.backup}.`
          : "Tiempos de la letra borrados. El audio no tenía tiempos.") + warningNote;
      const kind = result.warnings.length > 0 ? "info" : "ok";
      setLyricsStatus(message, kind);
      if (result.warnings.length > 0) setStatus(message, "info");
    } else {
      const message =
        `Se borraron los tiempos, pero el audio no se pudo recargar. ` +
        `Cierra y vuelve a abrir la canción. Respaldo: ${result.backup}.${warningNote}`;
      setLyricsStatus(message, "error");
      setStatus(message, "error");
    }
  } catch (e) {
    await reloadAudioSource(position);
    setLyricsStatus(`No se pudieron borrar los tiempos: ${e}`, "error");
  }
});

async function switchLyricsSource(source: "tag" | "manual") {
  if (needsLyricsSave()) await saveLyricsNow();
  if (needsLyricsSave()) return;
  try {
    const state = await invoke<LyricsState>("set_lyrics_source", { source });
    applyLyricsState(state);
    await requestFrame(Number(el.scrub.value), true);
    setLyricsStatus("Fuente de letra cambiada.", "ok");
  } catch (e) {
    setLyricsStatus(`No se pudo cambiar la letra: ${e}`, "error");
  }
}

el.lyricsUseTag.addEventListener("click", () => void switchLyricsSource("tag"));
el.lyricsUseManual.addEventListener("click", () =>
  void switchLyricsSource("manual"),
);

el.lyricsPlay.addEventListener("click", () => {
  if (playing) stopPlayback();
  else startPlayback();
  el.lyricsPlay.textContent = playing ? "❚❚" : "▶";
});

el.lyricsMark.addEventListener("click", () => {
  if (!project) return;
  if (editorCurrent < 0) editorCurrent = firstPendingIndex();
  if (!editorLines[editorCurrent]) {
    setLyricsStatus("No quedan líneas por marcar.", "info");
    return;
  }
  markStartAt(editorCurrent);
});

el.lyricsMarkEnd.addEventListener("click", () => {
  if (!project) return;
  if (editorCurrent < 0) editorCurrent = firstPendingIndex();
  const index = editorCurrent;
  if (!editorLines[index]) {
    setLyricsStatus("Elige una línea para marcar su final.", "info");
    return;
  }
  markEndAt(index, true);
});

el.lyricsUndo.addEventListener("click", () => {
  const action = markHistory.pop();
  if (!action) return;
  if (action.kind === "snapshot") {
    editorLines = action.lines.map((line) => ({ ...line }));
    editorCurrent = firstPendingIndex();
    el.lyricsTextarea.value = plainTextFromLines(editorLines);
    renderEditorLines();
    updateLyricsAvailability();
    markLyricsDirty();
    setLyricsStatus("Cierre de huecos deshecho.", "info");
    return;
  }
  const line = editorLines[action.index];
  if (!line) return;
  if (action.field === "start") {
    line.start_ms = null;
    line.end_ms = null;
  } else {
    line.end_ms = null;
  }
  editorCurrent = action.index;
  renderEditorLines();
  updateLyricsAvailability();
  markLyricsDirty();
  setLyricsStatus("Última marca deshecha.", "info");
});

el.lyricsAdd.addEventListener("click", () => {
  if (!project) return;
  const index = editorCurrent >= 0 ? editorCurrent + 1 : editorLines.length;
  editorLines.splice(index, 0, {
    text: "",
    start_ms: null,
    end_ms: null,
    effective_end_ms: null,
    blank: false,
  });
  editorCurrent = index;
  el.lyricsTextarea.value = plainTextFromLines(editorLines);
  renderEditorLines();
  updateLyricsAvailability();
  markLyricsDirty();
  const row = el.lyricsLines.children[index] as HTMLElement | undefined;
  row?.querySelector<HTMLInputElement>(".lyric-text")?.focus();
});

/** Atrapa el Tab dentro de un modal (los tres comparten el patrón). */
function trapTabIn(event: KeyboardEvent, modal: HTMLElement) {
  const focusable = Array.from(
    modal.querySelectorAll<HTMLElement>(
      "button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex='-1'])",
    ),
  ).filter((item) => !item.classList.contains("hidden"));
  if (focusable.length === 0) return;
  const first = focusable[0];
  const last = focusable[focusable.length - 1];
  const active = document.activeElement as HTMLElement | null;
  const inside = active !== null && modal.contains(active);
  if (event.shiftKey && (!inside || active === first)) {
    event.preventDefault();
    last.focus();
  } else if (!event.shiftKey && (!inside || active === last)) {
    event.preventDefault();
    first.focus();
  }
}

window.addEventListener("keydown", (event) => {
  if (!el.lyricsUnsavedModal.classList.contains("hidden")) {
    if (event.key === "Escape") {
      event.preventDefault();
      cancelUnsavedClose();
      return;
    }
    if (event.key === "Tab") {
      trapTabIn(event, el.lyricsUnsavedModal);
    }
    return;
  }
  if (!el.closeGapsModal.classList.contains("hidden")) {
    if (event.key === "Escape") {
      event.preventDefault();
      closeCloseGapsPreview();
      return;
    }
    if (event.key === "Tab") {
      trapTabIn(event, el.closeGapsModal);
    }
    return;
  }
  if (!el.lyricsModal.classList.contains("hidden") && event.key === "Tab") {
    trapTabIn(event, el.lyricsModal);
    return;
  }
  if (event.key !== "Escape") return;
  if (el.lyricsModal.classList.contains("hidden")) return;
  event.preventDefault();
  requestCloseLyricsEditor();
});

// --- valores por defecto ----------------------------------------------------

el.reset.addEventListener("click", async () => {
  if (!project || exporting) return;

  const message =
    "Se reinician el estilo y tamaño de la letra, la tipografía, los colores, " +
    "el fondo, la ficha, la portada, el encuadre, los fps y la posición del " +
    "logo de esta plantilla. Los datos de la ficha vuelven a los del archivo " +
    "de audio.\n\n" +
    "Se conservan la canción, la letra, el formato y la plantilla elegida.\n\n" +
    "Esta acción sobrescribe los ajustes guardados de esta canción.";
  let confirmed = false;
  try {
    confirmed = await confirmDialog(message, {
      title: "Volver a los valores por defecto",
      kind: "warning",
      okLabel: "Restablecer",
      cancelLabel: "Cancelar",
    });
  } catch (e) {
    setStatus(`No se pudo pedir confirmación: ${e}`, "error");
    return;
  }
  if (!confirmed) return;

  // Un autoguardado pendiente escribiría los valores viejos después del
  // reinicio: primero se vacía, y el reinicio manda.
  if (!(await flushSave())) return;
  if (saving !== null) {
    window.clearTimeout(saving);
    saving = null;
  }
  setStatus("Restableciendo valores…");

  try {
    const result = await invoke<ResetResult>("reset_project");
    project.meta = result.meta;
    project.params = result.params;
    project.fps = result.fps;
    project.format_profiles = result.format_profiles;
    project.wordmark = result.wordmark;
    project.has_audio_cover = result.has_audio_cover;
    project.has_badge = result.has_badge;

    fillMeta(result.meta);
    fillParams(result.params, result.fps);

    if (adjustingLogo) {
      adjustingLogo = false;
      logoHandle?.classList.add("hidden");
      if (logoBtn) logoBtn.textContent = "Ajustar logotipo…";
    }

    await requestFrame(Number(el.scrub.value), true);
    if (result.warnings.length > 0) {
      setStatus(
        `Valores restablecidos con avisos: ${result.warnings.join("; ")}`,
        "info",
      );
    } else {
      setStatus("Valores restablecidos.", "ok");
    }
  } catch (e) {
    setStatus(`No se pudo restablecer: ${e}`, "error");
  }
});

// Al cerrar la ventana no se pierde la última edición: si hay una escritura
// pendiente (los 400 ms del autoguardado), se guarda antes de cerrar.
// El cierre nunca queda bloqueado: si el guardado tarda o falla, se destruye
// la ventana igual pasado un plazo corto.
const win = getCurrentWindow();
let closing = false;
void win.onCloseRequested(async (event) => {
  // Un segundo cierre mientras se vacía la escritura pasa directo al cierre
  // nativo, para que nunca quede una ventana atascada.
  const lyricsPending = lyricsDirty || linesSyncPending;
  if (
    closing ||
    (saving === null && !saveInFlight && queuedSave === null && !lyricsPending)
  ) {
    return;
  }
  event.preventDefault();
  closing = true;
  const flushAll = (async () => {
    await flushSave();
    if (lyricsDirty || linesSyncPending) {
      await saveLyricsNow().catch(() => undefined);
      await lyricsSaveChain;
    }
  })();
  await Promise.race([
    flushAll.catch(() => undefined),
    new Promise((resolve) => window.setTimeout(resolve, 1500)),
  ]);
  await win.destroy();
});
