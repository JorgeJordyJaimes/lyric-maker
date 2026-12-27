//! Composición de un fotograma.
//!
//! El motor sabe tres cosas: dónde van las regiones, qué dice la máquina de
//! estados del tiempo y cuánto lleva sonando. Todo lo demás está precalculado:
//! el fondo se compone una vez y cada línea de letra se rasteriza una vez.
//!
//! Esta es la pieza que después alimenta tanto la previsualización como la
//! exportación, para que "lo que ves es lo que sale".

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use kumbia_core::timeline::{
    active_line_progress_with_median, display_at_with_median, Display, OUTRO_MS,
};
use kumbia_core::{
    AmbientBackdrop, ArtworkStyle, BackdropMode, Cue, FichaStyle, LyricDoc, Meta, ProgressStyle,
    Region, RenderSpec, Template, TemplateLayout, TextAlign,
};
use kumbia_paint::{font_family, rasterize, rasterize_scaled, rasterize_sized, Fonts, Raster};

mod boards_glossy;
mod boards_split;
mod color;
mod instrumental;
mod style;

use color::*;
pub use style::*;
mod lyrics;
use lyrics::*;

use crate::Skin;

use crate::RenderError;

/// Título y artista de la canción junto a la barra de progreso editorial.
#[derive(Clone)]
struct TrackArt {
    region: Pixels,
    title: Option<Arc<Raster>>,
    artist: Option<Arc<Raster>>,
}

/// Vista de exhibición de un segmento de la rockola (sin imágenes: esas van
/// aparte como bytes en `with_rockola`). Los tiempos son absolutos sobre el
/// audio maestro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RockolaSegmentView {
    pub start_ms: i64,
    pub end_ms: i64,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub year: Option<i32>,
    /// Líneas de letra de la canción, en orden, sin marcas de estrofa.
    pub lyrics: Vec<String>,
}

/// Vista de un cue de foto por época (la imagen va aparte como bytes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RockolaCueView {
    pub start_ms: i64,
    pub end_ms: i64,
    pub caption: Option<String>,
}

/// Un álbum único del mosaico, con sus variantes ya rasterizadas.
#[derive(Clone)]
struct RockolaAlbumArt {
    color: Option<Arc<Raster>>,
    gray: Option<Arc<Raster>>,
    title_on: Option<Arc<Raster>>,
    title_off: Option<Arc<Raster>>,
    year: Option<Arc<Raster>>,
}

/// Textos precacheados de una fila del índice y del tema actual del reproductor.
#[derive(Clone)]
struct RockolaRowArt {
    title_on: Option<Arc<Raster>>,
    title_off: Option<Arc<Raster>>,
    artist_on: Option<Arc<Raster>>,
    artist_off: Option<Arc<Raster>>,
    duration: Option<Arc<Raster>>,
    player_title: Option<Arc<Raster>>,
    player_artist: Option<Arc<Raster>>,
}

/// Portada grande, portada de pasarela y rótulos de un álbum en la plantilla
/// editorial de rockola.
#[derive(Clone)]
struct RockolaEditorialAlbum {
    large: Option<Arc<Raster>>,
    carousel: Option<Arc<Raster>>,
    carousel_gray: Option<Arc<Raster>>,
    title: Option<Arc<Raster>>,
    meta: Option<Arc<Raster>>,
}

/// Letra, tema en curso y fila del listado de un segmento editorial.
#[derive(Clone)]
struct RockolaEditorialSegment {
    lyrics: Option<Arc<Raster>>,
    now_playing: Option<Arc<Raster>>,
    row_on: Option<Arc<Raster>>,
    row_off: Option<Arc<Raster>>,
}

/// Piezas propias de la plantilla editorial de rockola.
struct RockolaEditorialState {
    albums: Vec<RockolaEditorialAlbum>,
    segments: Vec<RockolaEditorialSegment>,
    vinyl: Option<Arc<Raster>>,
    nav: Vec<Arc<Raster>>,
    right_link: Option<Arc<Raster>>,
    artist_headers: HashMap<String, Option<Arc<Raster>>>,
    empty_lyrics: Option<Arc<Raster>>,
    carousel_slots: usize,
    carousel_tile: f32,
    carousel_gap: f32,
}

/// Programación rockola ya rasterizada: fotos por cue/segmento, textos y tiles.
struct RockolaState {
    segments: Vec<RockolaSegmentView>,
    cues: Vec<RockolaCueView>,
    fade_ms: i64,
    cue_stages: Vec<Option<Arc<Raster>>>,
    segment_stages: Vec<Option<Arc<Raster>>>,
    albums: Vec<RockolaAlbumArt>,
    seg_album: Vec<usize>,
    rows: Vec<RockolaRowArt>,
    name_arts: HashMap<String, Option<Arc<Raster>>>,
    name_shadows: HashMap<String, Option<Arc<Raster>>>,
    era_arts: Vec<Option<Arc<Raster>>>,
    index_header: Option<Arc<Raster>>,
    mosaic_header: Option<Arc<Raster>>,
    /// Pestañas de la cabecera del perfil: Overview, Related, Videos, About.
    tabs: Vec<Arc<Raster>>,
    /// Números de fila del índice en la plantilla de perfil.
    row_numbers: Vec<Option<Arc<Raster>>>,
    player_static: Option<Arc<Raster>>,
    /// Tiempos del reproductor ya rasterizados por texto (tipografía limpia
    /// de la plantilla, no la `small_text` chicha de la barra clásica).
    times_cache: HashMap<String, Arc<Raster>>,
    mini_covers: Vec<Option<Arc<Raster>>>,
    mini_size: f32,
    grid_cols: usize,
    grid_tile: f32,
    grid_label_h: f32,
    grid_gap: f32,
    /// Piezas de la plantilla editorial (solo presente en ese layout).
    editorial: Option<RockolaEditorialState>,
}

/// Cabecera de la familia glossy: canción, artista y ficha del archivo.
#[derive(Clone)]
struct GlossyHeader {
    items: Vec<(Arc<Raster>, f32, f32, f32)>,
    /// Separadores verticales entre los metadatos: (x, y, alto).
    bars: Vec<(f32, f32, f32)>,
}

/// Parte de la línea de metadatos de Retrato.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SplitMetaPart {
    Artist,
    Album,
    Year,
    Label,
}

impl SplitMetaPart {
    fn field(self) -> MetaField {
        match self {
            Self::Artist => MetaField::Artist,
            Self::Album => MetaField::Album,
            Self::Year => MetaField::Year,
            Self::Label => MetaField::Label,
        }
    }
}

/// Reparto de datos del header de Retrato, antes de rasterizar.
#[derive(Debug, PartialEq, Eq)]
struct SplitHeaderSpec {
    meta: Vec<(SplitMetaPart, String)>,
    title: Option<String>,
    now_playing: Option<String>,
}

/// Header de Retrato ya rasterizado.
struct SplitHeader {
    meta: Vec<(Arc<Raster>, f32, f32)>,
    title: Option<(Arc<Raster>, f32, f32)>,
    now_playing: Option<Arc<Raster>>,
}

/// Datos de un barrido de karaoke sobre una línea ya rasterizada.
/// Pieza cacheada: el raster y, para la línea activa, su corte de barrido
/// (renglón + proporción) ya calculados una sola vez al rasterizar, en vez
/// de re-escanear el arte completo en cada fotograma.
/// Recuadro de una palabra dentro del raster de la línea activa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WordRect {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

#[derive(Clone)]
struct CachedArt {
    raster: Arc<Raster>,
    wipe: Option<(u32, f32)>,
    words: Option<Arc<Vec<WordRect>>>,
}

struct Wipe<'a> {
    art: &'a Raster,
    x: i32,
    y: i32,
    opacity: f32,
    progress: f32,
    /// Corte precomputado en `line_art`; `None` = una sola línea.
    split: Option<(u32, f32)>,
}

/// Raster de una línea cacheada con su corte de barrido y sus palabras.
struct LineArt {
    raster: Arc<Raster>,
    wipe: Option<(u32, f32)>,
    words: Option<Arc<Vec<WordRect>>>,
}

/// Busca el hueco horizontal entre dos renglones de una línea rasterizada.
///
/// Devuelve la coordenada `y` donde empieza el renglón inferior. Se apoya en
/// las filas realmente vacías del raster: es independiente del escalado y del
/// tamaño de fuente, a diferencia de comparar la altura con el tamaño.
fn row_split(art: &Raster) -> Option<u32> {
    let width = art.width() as usize;
    let height = art.height() as usize;
    if width == 0 || height < 8 {
        return None;
    }
    let data = art.data();
    // Una fila cuenta como tinta si supera un umbral bajo: el halo o la sombra
    // pueden dejar píxeles sueltos en el hueco entre renglones y no deben
    // impedir que se detecte.
    let min_ink = (width / 50).max(1);
    let row_has_ink = |y: usize| {
        let start = y * width * 4;
        data[start..start + width * 4]
            .chunks_exact(4)
            .filter(|px| px[3] > 8)
            .count()
            > min_ink
    };

    let mut best: Option<(usize, usize)> = None; // (inicio, alto)
    let mut run_start: Option<usize> = None;
    for y in 0..=height {
        let blank = y == height || !row_has_ink(y);
        match (blank, run_start) {
            (true, None) => run_start = Some(y),
            (false, Some(start)) => {
                let len = y - start;
                // Solo interesan los huecos entre renglones, no los márgenes.
                if len >= 2
                    && start >= height / 5
                    && y <= height * 4 / 5
                    && best.map_or(true, |(_, best_len)| len > best_len)
                {
                    best = Some((start, len));
                }
                run_start = None;
            }
            _ => {}
        }
    }
    best.map(|(start, len)| (start + len / 2) as u32)
}

/// Separa el raster de la línea activa en rectángulos por palabra.
///
/// Los límites se leen de la tinta real del raster (el hueco más ancho entre
/// glifos es el espacio) usando la cantidad de palabras del texto como guía,
/// así el barrido por palabra coincide con la tipografía y el escalado final.
fn word_boxes(art: &Raster, text: &str) -> Option<Vec<WordRect>> {
    let height = art.height();
    let mut rows: Vec<(u32, u32, usize)> = Vec::new();
    if let Some(split) = row_split(art) {
        let (first, second) = kumbia_core::lyrics::split_line(text)
            .unwrap_or_else(|| (text.to_string(), String::new()));
        rows.push((0, split, first.split_whitespace().count()));
        rows.push((split, height, second.split_whitespace().count()));
    } else {
        rows.push((0, height, text.split_whitespace().count()));
    }
    let mut boxes = Vec::new();
    for (y0, y1, count) in rows {
        if count == 0 || y1 <= y0 {
            continue;
        }
        boxes.extend(row_word_boxes(art, y0.min(height), y1.min(height), count));
    }
    (!boxes.is_empty()).then_some(boxes)
}

fn row_word_boxes(art: &Raster, y0: u32, y1: u32, word_count: usize) -> Vec<WordRect> {
    let width = art.width() as usize;
    let data = art.data();
    let height = y1.saturating_sub(y0);
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let mut ink = vec![false; width];
    for y in y0..y1 {
        let start = y as usize * width * 4;
        for (x, px) in data[start..start + width * 4].chunks_exact(4).enumerate() {
            if px[3] > 16 {
                ink[x] = true;
            }
        }
    }
    let mut runs: Vec<(u32, u32)> = Vec::new();
    let mut run_start: Option<usize> = None;
    for (x, has_ink) in ink
        .iter()
        .copied()
        .chain(std::iter::once(false))
        .enumerate()
    {
        match (has_ink, run_start) {
            (true, None) => run_start = Some(x),
            (false, Some(start)) => {
                if x > start {
                    runs.push((start as u32, x as u32));
                }
                run_start = None;
            }
            _ => {}
        }
    }
    if runs.is_empty() {
        return Vec::new();
    }
    if word_count <= 1 || runs.len() <= 1 {
        return vec![WordRect {
            x: runs[0].0,
            y: y0,
            w: runs[runs.len() - 1].1 - runs[0].0,
            h: height,
        }];
    }
    let mut gaps: Vec<(u32, usize)> = runs
        .windows(2)
        .enumerate()
        .map(|(i, pair)| (pair[1].0 - pair[0].1, i))
        .collect();
    gaps.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut cut = vec![false; runs.len() - 1];
    let cuts = word_count.saturating_sub(1).min(cut.len());
    for (_, index) in gaps.into_iter().take(cuts) {
        cut[index] = true;
    }
    let mut boxes = Vec::new();
    let mut first = 0usize;
    for i in 0..runs.len() {
        if i == runs.len() - 1 || cut[i] {
            let x0 = runs[first].0;
            let x1 = runs[i].1;
            boxes.push(WordRect {
                x: x0,
                y: y0,
                w: x1 - x0,
                h: height,
            });
            first = i + 1;
        }
    }
    boxes
}

/// Rectángulos ya resueltos a píxeles.
#[derive(Debug, Clone, Copy)]
struct Pixels {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Pixels {
    fn from_region(region: &Region, width: u32, height: u32) -> Self {
        let (x, y, w, h) = region.to_pixels(width, height);
        Self { x, y, w, h }
    }
}

/// Duración de la animación de entrada de una línea, en milisegundos.
pub const ENTRY_MS: i64 = 200;

/// Paleta de `docs/identidad/30-estilo-chicha.md`.
const BG: [u8; 4] = [0x14, 0x14, 0x14, 0xFF];
const BOARD: [u8; 4] = [0x1B, 0x1B, 0x1B, 0xFF];
const LIME: [u8; 4] = [0xC6, 0xF2, 0x4B, 0xFF];
/// Contorno de las líneas de contexto. Se mantiene fijo para que las
/// plantillas existentes conserven su aspecto.
const NEXT_INK: &str = "#08211F";
const MAGENTA: &str = "#E8326E";
const ORANGE: &str = "#FF7A29";

/// Componedor de fotogramas de un proyecto.
pub struct Renderer {
    fonts: Fonts,
    spec: RenderSpec,
    doc: LyricDoc,
    /// Mediana de intervalos entre versos, precomputada al construir: el
    /// documento no cambia durante un render y recalcularla por fotograma
    /// costaba asignaciones y sorts repetidos.
    median_interval_ms: Option<i64>,
    duration_ms: i64,
    bpm: Option<u32>,
    lyric: Pixels,
    progress: Pixels,
    /// Fondo ya compuesto: pizarra, collage y marco.
    board: Raster,
    canvas: Raster,
    /// Caché de piezas rasterizadas, por clave. Acotada por bytes (LRU):
    /// sin límite crecía con cada línea/reloj visto en un render largo.
    cache: HashMap<String, CachedArt>,
    /// Orden de inserción de la caché (frente = más vieja).
    cache_order: VecDeque<String>,
    /// Bytes estimados de la caché (`ancho × alto × 4` por entrada).
    cache_bytes: usize,
    note: Option<Arc<Raster>>,
    /// Wordmark de esquina, al tamaño de su región.
    wordmark: Option<(Raster, Pixels)>,
    /// Región del wordmark en la plantilla.
    wordmark_region: Option<Pixels>,
    /// Logo original sin escalar, para poder moverlo en vivo durante el ajuste.
    wordmark_base: Option<Arc<Raster>>,
    /// El manifiesto trae una posición global vieja y debe conservarla.
    manual_wordmark: bool,
    /// Etiqueta LETRA, derivada de la región de letra.
    sticker: Option<(Raster, Pixels)>,
    /// Wordmark grande del cierre.
    outro_wordmark: Option<Raster>,
    /// Configuración de la pantalla final.
    end_screen: EndScreenStyle,
    end_screen_start_ms: i64,
    end_screen_art: Option<Arc<Raster>>,
    /// Logo canónico para la pantalla final (cae al wordmark de T1).
    end_logo_base: Option<Arc<Raster>>,
    /// Portada ya encuadrada a su región.
    artwork: Option<(Arc<Raster>, Pixels)>,
    /// Imagen editorial de la familia, limpia y sin máscaras.
    badge: Option<(Arc<Raster>, Pixels)>,
    /// Logotipo del canal en la esquina superior de Editorial.
    editorial_logo: Option<(Arc<Raster>, Pixels)>,
    editorial_logo_base: Option<Arc<Raster>>,
    /// Nombre del artista sobre el panel de la foto.
    artist: Option<(Arc<Raster>, Pixels)>,
    /// Colores y opciones de la familia Editorial.
    editorial: EditorialStyle,
    /// Ficha documental ya rasterizada.
    ficha: Option<(Arc<Raster>, Pixels)>,
    /// Título y artista, ya rasterizados.
    title: Option<(Arc<Raster>, Pixels)>,
    /// Título y artista sobre la barra de progreso editorial.
    track: Option<TrackArt>,
    /// Regiones reservadas para los medios.
    artwork_region: Option<Pixels>,
    ficha_region: Option<Pixels>,
    title_region: Option<Pixels>,
    /// Región del título/artista junto al progreso.
    track_region: Option<Pixels>,
    /// Desplazamiento horizontal del grupo de pista, en fracción del ancho.
    meta_offset_x: f32,
    /// Desplazamiento vertical del grupo de pista, en fracción del alto.
    meta_offset_y: f32,
    /// Ajustes por campo de metadato.
    meta_overrides: MetaOverrides,
    /// Región del disco/portada editorial.
    cover_region: Option<Pixels>,
    /// Programación rockola (segmentos + cues de foto) ya rasterizada.
    rockola: Option<RockolaState>,
    /// Regiones de la plantilla rockola sin letra (`ROCKOLA_ARTISTA`).
    rb_photo_region: Option<Pixels>,
    rb_name_region: Option<Pixels>,
    rb_era_region: Option<Pixels>,
    rb_index_region: Option<Pixels>,
    rb_mosaic_region: Option<Pixels>,
    rb_player_region: Option<Pixels>,
    /// Regiones de la plantilla editorial de rockola.
    ed_cover_region: Option<Pixels>,
    ed_lyrics_region: Option<Pixels>,
    ed_carousel_region: Option<Pixels>,
    ed_header_region: Option<Pixels>,
    /// Región del logotipo superior editorial.
    logo_region: Option<Pixels>,
    /// Picos normalizados del audio para dibujar la onda.
    waveform: Vec<f32>,
    /// Nivel de detalle de la ficha.
    ficha_level: FichaLevel,
    /// Si la portada respira con un zoom lentísimo.
    breathe: bool,
    /// Tipografía elegida para las líneas de letra.
    lyric_font: crate::LyricFont,
    /// Tipografía de títulos y artista en la familia cinematográfica.
    title_font: Option<crate::LyricFont>,
    /// Tipografía de metadatos en la familia cinematográfica.
    meta_font: Option<crate::LyricFont>,
    /// Tipografía de tiempos y controles pequeños.
    ui_font: Option<crate::LyricFont>,
    /// Modo de fondo (sólido o portada difuminada).
    backdrop: BackdropMode,
    /// Colores, intensidad y dirección del degradado.
    gradient: GradientStyle,
    /// Composición tipográfica de la letra.
    lyric_layout: LyricLayout,
    /// Reproductor glossy: fondo ambiental oscuro y barra de transporte.
    glossy: bool,
    /// La portada difuminada se ve como textura del fondo en vez de fundirse
    /// en un color plano. Solo lo declaran las plantillas que lo piden.
    ambient: Option<AmbientBackdrop>,
    /// Composición general de la plantilla.
    layout: TemplateLayout,
    /// Familia visual del raíl instrumental.
    instrumental_style: InstrumentalStyle,
    /// Cabecera del reproductor glossy.
    glossy_header: Option<GlossyHeader>,
    /// Cabecera de Retrato: metadatos, título y canción del reproductor.
    split_header: Option<SplitHeader>,
    /// Estilo de marco para la portada.
    artwork_style: ArtworkStyle,
    /// Estilo de la ficha.
    ficha_style: FichaStyle,
    /// Estilo de la barra de progreso.
    progress_style: ProgressStyle,
    /// Si la portada admite encuadre manual en horizontal.
    framing: bool,
    /// Alineación de la ficha.
    ficha_align: TextAlign,
    /// Si se muestra el sticker `LETRA`.
    show_sticker: bool,
    /// SVG de pizarra guardado para recomponer sobre fondo difuminado en `with_media`.
    board_svg: String,
    /// Búfer reutilizable para encuadrar la portada sin asignar por fotograma.
    scratch: Option<Raster>,
    /// Estilo, paleta y subrayado de la línea activa.
    look: Look,
    /// Cómo avanza el resaltado de la línea activa.
    highlight: HighlightMode,
    /// Punto focal de la portada dentro de su región (0–1).
    artwork_focus_x: f32,
    artwork_focus_y: f32,
    /// Zoom de la portada sobre el encuadre base.
    artwork_zoom: f32,
    /// Cubrir o contener la portada dentro de su región.
    artwork_fit: ArtworkFit,
    /// Degradaciones silenciosas detectadas al componer (máximo 8, sin repetir).
    ///
    /// El contrato del producto es «lo que ves es lo que sale»: si una capa no
    /// se pudo dibujar, el video sale sin ella **y alguien tiene que enterarse**.
    /// Antes cada `.ok()?` se tragaba el fallo y una estrofa podía evaporarse
    /// sin que ni la preview ni el export dijeran nada.
    warnings: RefCell<Vec<String>>,
}

/// Cuánta información lleva la ficha.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FichaLevel {
    /// Artista, álbum, sello · catálogo, año · BPM.
    Full,
    /// Artista y año · BPM.
    Minimal,
    /// Nada.
    Hidden,
}

#[derive(Clone, Copy)]
enum FichaRowKind {
    Artist,
    Title,
    Album,
    Details,
}

impl FichaRowKind {
    fn scale(self, style: &EditorialStyle) -> f32 {
        match self {
            Self::Artist => style.artist_scale,
            Self::Title => style.title_scale,
            Self::Album => style.meta_scales[0],
            Self::Details => (style.meta_scales[1] + style.meta_scales[2]) * 0.5,
        }
        .clamp(0.6, 1.6)
    }
}

/// Segmento de una fila de ficha. Permite que Sello y Año compartan línea
/// pero conserven color y desplazamiento propios.
struct FichaSegment {
    text: String,
    color: &'static str,
    field: MetaField,
}

struct FichaRow {
    segments: Vec<FichaSegment>,
    kind: FichaRowKind,
}

/// Tipografía con la que se pinta una fila de ficha.
struct MetaTextStyle<'a> {
    anchor: &'a str,
    font: &'a str,
    weight: u16,
    size: f32,
    spacing: f32,
}

impl FichaLevel {
    /// Interpreta el valor del parámetro de plantilla.
    pub fn parse(value: Option<&str>) -> Self {
        match value {
            Some("minimal") => Self::Minimal,
            Some("hidden") => Self::Hidden,
            _ => Self::Full,
        }
    }
}

impl Renderer {
    /// Prepara un compositor para un proyecto.
    pub fn new(
        fonts: Fonts,
        spec: RenderSpec,
        template: &Template,
        doc: &LyricDoc,
        duration_ms: i64,
        skin: &Skin,
    ) -> Result<Self, RenderError> {
        template
            .validate()
            .map_err(|e| RenderError::InvalidTemplate(e.to_string()))?;

        // La rockola sin letra (`ROCKOLA_ARTISTA`) no tiene regiones lyric/progress: su
        // composición no pasa por la máquina de letra ni por la barra clásica.
        // El placeholder solo existe para no arrastrar Option por el resto del
        // constructor; compose ramifica antes de tocarlas.
        let dummy = Region {
            x: 0.0,
            y: 0.0,
            w: 0.01,
            h: 0.01,
        };
        let lyric = template.region("lyric").unwrap_or(&dummy);
        let progress = template.region("progress").unwrap_or(&dummy);

        let lyric = Pixels::from_region(lyric, spec.width, spec.height);
        let progress = Pixels::from_region(progress, spec.width, spec.height);
        let wordmark = template
            .region("wordmark")
            .map(|r| Pixels::from_region(r, spec.width, spec.height));
        let artwork_region = template
            .region("artwork")
            .map(|r| Pixels::from_region(r, spec.width, spec.height));
        let ficha_region = template
            .region("ficha")
            .map(|r| Pixels::from_region(r, spec.width, spec.height));
        let title_region = template
            .region("title")
            .map(|r| Pixels::from_region(r, spec.width, spec.height));
        let track_region = template
            .region("track")
            .map(|r| Pixels::from_region(r, spec.width, spec.height));
        let cover_region = template
            .region("cover")
            .map(|r| Pixels::from_region(r, spec.width, spec.height));
        let logo_region = template
            .region("logo")
            .map(|r| Pixels::from_region(r, spec.width, spec.height));
        let rb_region = |name: &str| {
            template
                .region(name)
                .map(|r| Pixels::from_region(r, spec.width, spec.height))
        };
        let rb_photo_region = rb_region("artist_photo");
        let rb_name_region = rb_region("name");
        let rb_era_region = rb_region("era");
        let rb_index_region = rb_region("index");
        let rb_mosaic_region = rb_region("mosaic");
        let rb_player_region = rb_region("player");
        let ed_cover_region = rb_region("album_cover");
        let ed_lyrics_region = rb_region("lyrics");
        let ed_carousel_region = rb_region("carousel");
        let ed_header_region = rb_region("header");

        let mut renderer = Self {
            fonts,
            spec: spec.clone(),
            doc: doc.clone(),
            median_interval_ms: kumbia_core::timeline::median_interval_ms(doc),
            duration_ms: duration_ms.max(1),
            bpm: None,
            lyric,
            progress,
            board: Raster::new(spec.width, spec.height),
            canvas: Raster::new(spec.width, spec.height),
            cache: HashMap::new(),
            cache_order: VecDeque::new(),
            cache_bytes: 0,
            note: None,
            wordmark: None,
            wordmark_region: wordmark,
            wordmark_base: None,
            manual_wordmark: template.manual_wordmark,
            sticker: None,
            outro_wordmark: None,
            end_screen: EndScreenStyle::default(),
            end_screen_start_ms: 0,
            end_screen_art: None,
            end_logo_base: None,
            artwork: None,
            badge: None,
            editorial_logo: None,
            editorial_logo_base: None,
            artist: None,
            editorial: EditorialStyle::default(),
            ficha: None,
            title: None,
            track: None,
            artwork_region,
            ficha_region,
            title_region,
            track_region,
            meta_offset_x: 0.0,
            meta_offset_y: 0.0,
            meta_overrides: MetaOverrides::new(),
            cover_region,
            logo_region,
            rockola: None,
            rb_photo_region,
            rb_name_region,
            rb_era_region,
            rb_index_region,
            rb_mosaic_region,
            rb_player_region,
            ed_cover_region,
            ed_lyrics_region,
            ed_carousel_region,
            ed_header_region,
            waveform: Vec::new(),
            ficha_level: FichaLevel::Full,
            breathe: false,
            lyric_font: crate::LyricFont::default(),
            title_font: None,
            meta_font: None,
            ui_font: None,
            backdrop: template.backdrop,
            gradient: GradientStyle::default(),
            lyric_layout: LyricLayout::default(),
            glossy: template.glossy,
            ambient: template.ambient,
            layout: template.layout,
            instrumental_style: InstrumentalStyle::for_template(template),
            glossy_header: None,
            split_header: None,
            artwork_style: template.artwork_style,
            ficha_style: template.ficha_style,
            progress_style: template.progress_style,
            framing: template.framing,
            ficha_align: template.ficha_align,
            show_sticker: template.sticker,
            board_svg: skin.board_svg.clone(),
            scratch: None,
            look: Look::default(),
            highlight: HighlightMode::Wipe,
            artwork_focus_x: 0.5,
            artwork_focus_y: 0.5,
            artwork_zoom: 1.0,
            artwork_fit: ArtworkFit::Cover,
            warnings: RefCell::new(Vec::new()),
        };
        renderer.board = renderer.build_board(skin);
        renderer.note = if template.note {
            renderer.render_note(skin).map(Arc::new)
        } else {
            None
        };
        if template.note && renderer.note.is_none() {
            renderer
                .warn("la piel no tiene nota utilizable; el cierre y el ornamento quedan sin nota");
        }
        if renderer.show_sticker {
            renderer.sticker = renderer.build_sticker(skin);
            if renderer.sticker.is_none() {
                renderer.warn("la etiqueta LETRA no se pudo rasterizar");
            }
        }

        let brand = skin
            .wordmark_png
            .as_deref()
            .map(Raster::from_png)
            .transpose()
            .map_err(|e| RenderError::Asset(format!("wordmark: {e}")))?
            .map(Arc::new);
        renderer.wordmark = match (brand.as_deref(), wordmark) {
            // El ajuste global viejo se conserva tal cual: solo aplica a
            // proyectos que todavía no migraron a `logo_customized`.
            (Some(base), Some(rect)) if template.manual_wordmark => {
                renderer.build_wordmark(base, rect)
            }
            (Some(base), Some(rect)) => renderer.build_editorial_logo(base, rect),
            _ => None,
        };
        renderer.outro_wordmark = brand
            .as_deref()
            .and_then(|base| renderer.build_outro_wordmark(base));
        // El cierre usa el logotipo oficial del canal, no el wordmark de la
        // plantilla: Editorial no trae uno y el logo debe ser el mismo en todas.
        let end_logo = Raster::from_png(crate::end_screen_assets::LOGO_PNG)
            .ok()
            .map(Arc::new)
            .or_else(|| {
                brand.clone().or_else(|| {
                    Skin::embedded()
                        .wordmark_png
                        .as_deref()
                        .and_then(|bytes| Raster::from_png(bytes).ok())
                        .map(Arc::new)
                })
            });
        renderer.end_logo_base = end_logo;
        renderer.wordmark_base = brand;
        Ok(renderer)
    }

    /// Adjunta la pantalla final y el instante en que empieza.
    pub fn with_end_screen(mut self, style: EndScreenStyle, start_ms: i64) -> Self {
        self.end_screen = style;
        self.end_screen_start_ms = start_ms.max(0);
        self.end_screen_art = if self.end_screen.enabled {
            Some(Arc::new(self.build_end_screen()))
        } else {
            None
        };
        self
    }

    /// Cambia el final del clip sin reconstruir el arte del cierre.
    pub fn set_end_screen_end(&mut self, end_ms: i64) {
        self.end_screen_start_ms = (end_ms - self.end_screen.duration_ms).max(0);
    }

    /// Fija directamente el inicio del cierre (vertical: después del Short).
    pub fn set_end_screen_start(&mut self, start_ms: i64) {
        self.end_screen_start_ms = start_ms.max(0);
    }

    /// Duración configurada del cierre activo.
    pub fn end_screen_duration_ms(&self) -> i64 {
        self.end_screen.duration_ms
    }

    /// Fija el BPM del tema, que gobierna el latido de la nota.
    pub fn with_bpm(mut self, bpm: Option<u32>) -> Self {
        self.bpm = bpm.filter(|b| (20..=300).contains(b));
        self
    }

    /// Adjunta la portada y los datos de la ficha.
    ///
    /// Ambos son opcionales y se resuelven una sola vez: la ficha se reacomoda
    /// según los datos que existan y la portada se encuadra a su región.
    pub fn with_media(mut self, meta: &Meta, artwork: Option<&[u8]>, badge: Option<&[u8]>) -> Self {
        // La portada se decodifica una sola vez para todas las capas que la
        // usan (fondo, región de portada e imagen del disco): antes cada
        // constructor volvía a decodificar los mismos bytes.
        let decoded_artwork: Option<Raster> =
            artwork.and_then(|bytes| Raster::from_image_bytes(bytes).ok());
        if self.glossy && self.layout != TemplateLayout::SplitPlayer {
            // La cabecera y el desplazamiento del grupo pueden mover la ficha
            // sobre la lista: la lista se acota al hueco real entre ambas.
            let h = self.spec.height as f32;
            let min = self
                .ficha_region
                .map(|region| region.y + region.h + h * 0.01)
                .unwrap_or(0.0);
            let max = (self.glossy_bar_top() - h * 0.01 - self.lyric.h).max(min);
            self.lyric.y = self.lyric.y.clamp(min, max);
        }
        if self.layout == TemplateLayout::SplitPlayer {
            self.board = self.build_split_board(decoded_artwork.as_ref());
            self.clamp_split_lyric();
        } else {
            if self.backdrop == BackdropMode::Gradient {
                self.board = self.build_gradient_board(decoded_artwork.as_ref());
            }
            if self.backdrop == BackdropMode::Editorial {
                self.board = self.build_editorial_board();
            }
            if self.glossy {
                self.board = self.build_glossy_board(artwork, decoded_artwork.as_ref());
            }
        }
        if self.backdrop == BackdropMode::AmbientArtwork {
            if let Some(bytes) = artwork {
                if let Some(ambient) = self.build_ambient_board(bytes) {
                    self.board = ambient;
                } else {
                    self.warn("el fondo ambiental no se pudo construir; se usa la pizarra");
                }
            }
        }
        if let Some(region) = self.artwork_region {
            self.artwork = self
                .build_artwork_from(decoded_artwork.as_ref(), region)
                .map(|r| (Arc::new(r), region));
            if artwork.is_some() && self.artwork.is_none() {
                self.warn("la portada embebida no se pudo decodificar; el video sale sin ella");
            }
            self.scratch = Some(Raster::new(region.w as u32, region.h as u32));
        }
        if let Some(region) = self.cover_region {
            if self.backdrop == BackdropMode::Editorial && self.editorial.show_cover {
                if let Some(bytes) = badge {
                    // Si el disco son los mismos bytes que la portada, se
                    // reusa su decodificación en vez de decodificar otra vez.
                    let decoded_badge: Option<Raster> = match artwork {
                        Some(source) if source == bytes => None,
                        _ => Raster::from_image_bytes(bytes).ok(),
                    };
                    let badge_image: Option<&Raster> = if artwork == Some(bytes) {
                        decoded_artwork.as_ref()
                    } else {
                        decoded_badge.as_ref()
                    };
                    self.badge = badge_image
                        .and_then(|image| self.build_editorial_badge_from(image, region))
                        .map(|(composite, rect)| (Arc::new(composite), rect));
                    if self.badge.is_none() {
                        self.warn(
                            "la imagen del disco no se pudo decodificar; el video sale sin ella",
                        );
                    }
                }
            }
        }
        if self.backdrop == BackdropMode::Editorial && self.editorial.show_logo {
            let logo_base = self
                .editorial_logo_base
                .as_deref()
                .or(self.end_logo_base.as_deref());
            if let (Some(region), Some(base)) = (self.logo_region, logo_base) {
                self.editorial_logo = self
                    .build_editorial_logo(base, region)
                    .map(|(art, rect)| (Arc::new(art), rect));
                if self.editorial_logo.is_none() {
                    self.warn("el logotipo editorial no se pudo decodificar");
                }
            }
        }
        if self.editorial.show_artist || self.editorial.photo_text_enabled {
            if let Some(region) = self.artwork_region {
                let show = if self.backdrop == BackdropMode::Editorial {
                    self.editorial.show_artist
                } else {
                    self.editorial.photo_text_enabled
                };
                if show {
                    self.artist = self
                        .build_editorial_artist(meta, region)
                        .map(|(art, rect)| (Arc::new(art), rect));
                }
            }
        }
        if self.backdrop == BackdropMode::Editorial {
            if let Some(region) = self.track_region {
                self.track = self.build_editorial_track(meta, region);
            }
        }
        if self.glossy && self.layout != TemplateLayout::SplitPlayer {
            self.glossy_header = self.build_glossy_header(meta);
        }
        if self.layout == TemplateLayout::SplitPlayer {
            self.split_header = self.build_split_header(meta);
        }
        if let Some(region) = self.ficha_region {
            if self.glossy {
                // La cabecera glossy tiene su propia composición; la ficha
                // editorial en fila no se construye para esta familia.
            } else {
                let build_region = self.scaled_meta_region(region);
                self.ficha = self
                    .build_ficha(meta, build_region)
                    .map(|r| (Arc::new(r), build_region));
                let expected = if self.ficha_style == FichaStyle::Editorial {
                    !editorial_metadata(meta, self.ficha_level).is_empty()
                } else {
                    !ficha_rows(meta, self.ficha_level).is_empty()
                };
                if self.ficha.is_none() && expected {
                    self.warn("la ficha no se pudo rasterizar; el video sale sin ella");
                }
            }
        }
        if let Some(region) = self.title_region {
            let build_region = self.scaled_meta_region(region);
            self.title = self
                .build_title(meta, build_region)
                .map(|r| (Arc::new(r), build_region));
            if self.title.is_none() && clean(&meta.title).is_some() {
                self.warn("el título no se pudo rasterizar");
            }
        }
        self
    }

    /// Adjunta la programación rockola: segmentos, cues de foto y sus imágenes
    /// ya decodificadas. Todo se rasteriza una vez acá (etapas de foto, textos
    /// del índice/nombre/época, tiles del mosaico y reproductor fijo); el bucle
    /// de fotogramas solo elige y dibuja.
    pub fn with_rockola(
        mut self,
        segments: Vec<RockolaSegmentView>,
        cues: Vec<RockolaCueView>,
        segment_artworks: Vec<Option<Vec<u8>>>,
        segment_photos: Vec<Option<Vec<u8>>>,
        cue_images: Vec<Vec<u8>>,
        fade_ms: i64,
    ) -> Self {
        let profile = self.layout == TemplateLayout::RockolaPerfil;
        let photo_region = self.rb_photo_region.unwrap_or(Pixels {
            x: 0.0,
            y: 0.0,
            w: self.spec.width as f32,
            h: self.spec.height as f32 * 0.893,
        });
        let decode = |bytes: &[u8]| Raster::from_image_bytes(bytes).ok();

        let mut cue_stages = Vec::with_capacity(cues.len());
        for (i, bytes) in cue_images.iter().enumerate() {
            let stage = decode(bytes)
                .and_then(|img| {
                    if profile {
                        self.rp_stage(&img, photo_region)
                    } else {
                        self.rb_stage(&img, photo_region)
                    }
                })
                .map(Arc::new);
            if stage.is_none() {
                let _ = i;
                self.warn("una foto de época no se pudo decodificar; se usa la foto del segmento");
            }
            cue_stages.push(stage);
        }

        let mut segment_stages = Vec::with_capacity(segments.len());
        for i in 0..segments.len() {
            let bytes = if profile {
                // En la plantilla de perfil la foto es del artista: no se
                // sustituye por la portada del álbum si falta.
                segment_photos.get(i).and_then(|o| o.as_deref())
            } else {
                segment_photos
                    .get(i)
                    .and_then(|o| o.as_deref())
                    .or_else(|| segment_artworks.get(i).and_then(|o| o.as_deref()))
            };
            let stage = bytes
                .and_then(decode)
                .and_then(|img| {
                    if profile {
                        self.rp_stage(&img, photo_region)
                    } else {
                        self.rb_stage(&img, photo_region)
                    }
                })
                .map(Arc::new);
            segment_stages.push(stage);
        }

        // Álbumes únicos del mosaico (por nombre normalizado; sin álbum, cada
        // segmento es su propio tile).
        let mut seg_album = Vec::with_capacity(segments.len());
        let mut album_keys: Vec<String> = Vec::new();
        let mut album_title: Vec<String> = Vec::new();
        let mut album_year: Vec<Option<i32>> = Vec::new();
        let mut album_first_art: Vec<Option<usize>> = Vec::new();
        for (i, seg) in segments.iter().enumerate() {
            let key = match clean(&seg.album) {
                Some(name) => format!("album:{}", name.to_lowercase()),
                None => format!("seg:{i}"),
            };
            let idx = match album_keys.iter().position(|k| *k == key) {
                Some(idx) => idx,
                None => {
                    album_keys.push(key);
                    album_title.push(
                        clean(&seg.album)
                            .or_else(|| clean(&seg.title))
                            .unwrap_or_default()
                            .to_string(),
                    );
                    album_year.push(seg.year);
                    album_first_art.push(None);
                    album_keys.len() - 1
                }
            };
            if album_year[idx].is_none() {
                album_year[idx] = seg.year;
            }
            if album_first_art[idx].is_none()
                && segment_artworks.get(i).and_then(|o| o.as_deref()).is_some()
            {
                album_first_art[idx] = Some(i);
            }
            seg_album.push(idx);
        }

        let mosaic_region = self.rb_mosaic_region.unwrap_or(Pixels {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        });
        let mosaic_header_h = (mosaic_region.h * 0.09).clamp(18.0, 32.0);
        let mosaic_inner = Pixels {
            x: mosaic_region.x,
            y: mosaic_region.y + mosaic_header_h,
            w: mosaic_region.w,
            h: (mosaic_region.h - mosaic_header_h).max(1.0),
        };
        let (grid_cols, grid_tile, grid_label_h, grid_gap) = if profile {
            rp_grid_layout(mosaic_inner, album_keys.len().max(1))
        } else {
            let (cols, tile, label_h) = rb_grid_layout(mosaic_inner, album_keys.len().max(1));
            (cols, tile, label_h, 12.0)
        };

        let mut albums = Vec::with_capacity(album_keys.len());
        for (idx, title) in album_title.iter().enumerate() {
            let color = album_first_art[idx]
                .and_then(|si| segment_artworks.get(si).and_then(|o| o.as_deref()))
                .and_then(decode)
                .and_then(|img| {
                    self.build_artwork_from(
                        Some(&img),
                        Pixels {
                            x: 0.0,
                            y: 0.0,
                            w: grid_tile,
                            h: grid_tile,
                        },
                    )
                })
                .map(Arc::new);
            let gray = color.clone().map(|art| {
                let mut copy = (*art).clone();
                for px in copy.pixmap.data_mut().chunks_exact_mut(4) {
                    let lum =
                        (px[0] as u32 * 2126 + px[1] as u32 * 7152 + px[2] as u32 * 722) / 10000;
                    px[0] = lum as u8;
                    px[1] = lum as u8;
                    px[2] = lum as u8;
                }
                Arc::new(copy)
            });
            let label_size = (grid_tile * 0.14).clamp(12.0, 22.0);
            let (off_color, year_color) = if profile {
                ("#B8CCDC", "#8FA8BC")
            } else {
                ("#AABCC8", "#8CA0B2")
            };
            let title_off = self
                .editorial_text_art(title, label_size, 700, off_color, grid_tile)
                .map(Arc::new);
            let title_on = self
                .editorial_text_art(title, label_size, 700, "#FFFFFF", grid_tile)
                .map(Arc::new);
            let year_scale = if profile { 0.82 } else { 0.85 };
            let year = album_year[idx]
                .and_then(|y| {
                    self.editorial_text_art(
                        &y.to_string(),
                        label_size * year_scale,
                        600,
                        year_color,
                        grid_tile,
                    )
                })
                .map(Arc::new);
            albums.push(RockolaAlbumArt {
                color,
                gray,
                title_on,
                title_off,
                year,
            });
        }

        // Textos del índice y del reproductor, por segmento.
        let index_region = self.rb_index_region.unwrap_or(Pixels {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        });
        let (index_header_h, _pitch, title_size, artist_size) = if profile {
            rp_index_layout(index_region, segments.len().max(1))
        } else {
            rb_index_layout(index_region, segments.len().max(1))
        };
        let dur_size = if profile {
            (title_size * 0.78).clamp(14.0, 22.0)
        } else {
            (title_size * 0.9).clamp(11.0, 24.0)
        };
        let (title_off_color, artist_on_color, artist_off_color, dur_color) = if profile {
            ("#C6D8E5", "#E4EEF6", "#9FB8CB", "#D7E4EF")
        } else {
            ("#D7E2EC", "#E8EEF2", "#AABCC8", "#DCE6EE")
        };
        let text_max = if profile {
            (index_region.w - 175.0).max(80.0)
        } else {
            (index_region.w - 150.0).max(80.0)
        };
        let mut rows = Vec::with_capacity(segments.len());
        for seg in &segments {
            let title = clean(&seg.title).unwrap_or("");
            let artist = clean(&seg.artist).unwrap_or("");
            let dur = clock(seg.end_ms - seg.start_ms);
            rows.push(RockolaRowArt {
                title_on: self
                    .editorial_text_art(title, title_size, 700, "#FFFFFF", text_max)
                    .map(Arc::new),
                title_off: self
                    .editorial_text_art(title, title_size, 700, title_off_color, text_max)
                    .map(Arc::new),
                artist_on: self
                    .editorial_text_art(artist, artist_size, 600, artist_on_color, text_max)
                    .map(Arc::new),
                artist_off: self
                    .editorial_text_art(artist, artist_size, 600, artist_off_color, text_max)
                    .map(Arc::new),
                duration: self
                    .editorial_text_art(&dur, dur_size, 600, dur_color, 90.0)
                    .map(Arc::new),
                player_title: self
                    .editorial_text_art(title, 22.0, 700, "#FFFFFF", 400.0)
                    .map(Arc::new),
                player_artist: self
                    .editorial_text_art(artist, 17.0, 600, "#AABECD", 400.0)
                    .map(Arc::new),
            });
        }
        let row_numbers = if profile {
            (1..=segments.len())
                .map(|n| {
                    self.editorial_text_art(&n.to_string(), dur_size * 0.86, 600, "#9FB8CC", 48.0)
                        .map(Arc::new)
                })
                .collect()
        } else {
            Vec::new()
        };

        // Nombre grande por artista distinto y rótulo por cue.
        let name_region = self.rb_name_region.unwrap_or(Pixels {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        });
        let era_region = self.rb_era_region.unwrap_or(Pixels {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        });
        let name_size = if profile {
            (name_region.h * 0.88).clamp(28.0, 140.0)
        } else {
            (name_region.h * 0.8).clamp(28.0, 100.0)
        };
        let name_weight = if profile { 700 } else { 800 };
        let mut name_arts: HashMap<String, Option<Arc<Raster>>> = HashMap::new();
        let mut name_shadows: HashMap<String, Option<Arc<Raster>>> = HashMap::new();
        for seg in &segments {
            let key = clean(&seg.artist)
                .or_else(|| clean(&seg.title))
                .unwrap_or("")
                .to_string();
            if let std::collections::hash_map::Entry::Vacant(entry) = name_arts.entry(key.clone()) {
                let art = self
                    .editorial_text_art(
                        &key,
                        name_size,
                        name_weight,
                        "#FFFFFF",
                        name_region.w.max(80.0),
                    )
                    .map(Arc::new);
                entry.insert(art);
                let shadow = if profile {
                    self.editorial_text_art(
                        &key,
                        name_size,
                        name_weight,
                        "#061320",
                        name_region.w.max(80.0),
                    )
                    .map(Arc::new)
                } else {
                    None
                };
                name_shadows.insert(key.clone(), shadow);
            }
        }
        let (era_color, era_weight) = if profile {
            ("#DCEAF5", 600)
        } else {
            ("#FFFFFF", 700)
        };
        let era_arts: Vec<Option<Arc<Raster>>> = cues
            .iter()
            .map(|cue| {
                cue.caption
                    .as_deref()
                    .and_then(|c| {
                        self.editorial_text_art(
                            c,
                            (era_region.h * 0.62).clamp(16.0, 36.0),
                            era_weight,
                            era_color,
                            era_region.w.max(80.0),
                        )
                    })
                    .map(Arc::new)
            })
            .collect();

        let header_text = if profile { "POPULAR" } else { "TEMAS" };
        let header_scale = if profile { 0.58 } else { 0.62 };
        let index_header_size = (index_header_h * header_scale).clamp(14.0, 24.0);
        let mosaic_header_size = (mosaic_header_h * header_scale).clamp(14.0, 24.0);
        let index_header = self
            .text_art_spaced(
                header_text,
                index_header_size,
                700,
                "#BCD6E4",
                index_region.w,
                if profile {
                    index_header_size * 0.16
                } else {
                    0.6
                },
            )
            .map(Arc::new);
        let mosaic_header = self
            .text_art_spaced(
                "ÁLBUMES",
                mosaic_header_size,
                700,
                "#BCD6E4",
                mosaic_region.w,
                if profile {
                    mosaic_header_size * 0.16
                } else {
                    0.6
                },
            )
            .map(Arc::new);
        let tabs: Vec<Arc<Raster>> = if profile {
            let size = (self.spec.height as f32 * 0.022).clamp(18.0, 42.0);
            ["Overview", "Related", "Videos", "About"]
                .iter()
                .enumerate()
                .filter_map(|(i, name)| {
                    let (color, weight) = if i == 0 {
                        ("#FFFFFF", 600)
                    } else {
                        ("#B8CFE0", 500)
                    };
                    self.text_art_spaced(name, size, weight, color, 260.0, 0.4)
                        .map(Arc::new)
                })
                .collect()
        } else {
            Vec::new()
        };

        // Miniaturas del reproductor por segmento. En el perfil escalan con la
        // barra (79 % de su alto); R-B conserva su tamaño fijo de siempre.
        let mini_size = if profile {
            self.rb_player_region
                .map(|r| (r.h * 0.79).round())
                .unwrap_or(84.0)
        } else {
            64.0
        };
        let mut mini_covers = Vec::with_capacity(segments.len());
        for (i, &album_idx) in seg_album.iter().enumerate() {
            let bytes = segment_artworks
                .get(i)
                .and_then(|o| o.as_deref())
                .or_else(|| {
                    album_first_art
                        .get(album_idx)
                        .and_then(|o| *o)
                        .and_then(|si| segment_artworks.get(si).and_then(|o| o.as_deref()))
                });
            let mini = bytes
                .and_then(decode)
                .and_then(|img| {
                    self.build_artwork_from(
                        Some(&img),
                        Pixels {
                            x: 0.0,
                            y: 0.0,
                            w: mini_size,
                            h: mini_size,
                        },
                    )
                })
                .map(Arc::new);
            mini_covers.push(mini);
        }

        let player_static = self.rb_player_region.map(rockola_player_static);
        let editorial = if self.layout == TemplateLayout::RockolaEditorial {
            Some(self.build_rockola_editorial(
                &segments,
                &seg_album,
                &album_title,
                &album_year,
                &album_first_art,
                &segment_artworks,
            ))
        } else {
            None
        };

        self.rockola = Some(RockolaState {
            segments,
            cues,
            fade_ms: fade_ms.clamp(0, 1_500),
            cue_stages,
            segment_stages,
            albums,
            seg_album,
            rows,
            name_arts,
            name_shadows,
            era_arts,
            index_header,
            mosaic_header,
            tabs,
            row_numbers,
            player_static,
            times_cache: HashMap::new(),
            mini_covers,
            mini_size,
            grid_cols,
            grid_tile,
            grid_label_h,
            grid_gap,
            editorial,
        });
        self
    }

    /// Etapa de la plantilla de perfil: foto a la izquierda, con un encuadre
    /// que prioriza la parte alta en retratos para no cortar la cabeza, y una
    /// veladura suave abajo para que el nombre y la época se lean.
    fn rp_stage(&self, image: &Raster, region: Pixels) -> Option<Raster> {
        let (w, h) = (region.w as u32, region.h as u32);
        if w == 0 || h == 0 {
            return None;
        }
        let mut stage = Raster::new(w, h);
        let scale = (w as f32 / image.width() as f32).max(h as f32 / image.height() as f32);
        let drawn_h = image.height() as f32 * scale;
        // En retratos (que se recortan en vertical al cubrir la región) se
        // muestra la parte superior: la cara y el torso, no la cintura.
        let focus_y = if drawn_h > h as f32 { 0.36 } else { 0.5 };
        let center_x = w as f32 * 0.5;
        let center_y = h as f32 * 0.5 + (0.5 - focus_y) * drawn_h;
        stage.draw_centered(image, center_x, center_y, scale, 1.0);

        let mut vgrad = Raster::new(1, 256);
        {
            let data = vgrad.pixmap.data_mut();
            for i in 0..256usize {
                let p = ((i as f32 - 150.0) / 105.0).clamp(0.0, 1.0);
                data[i * 4 + 3] = (p * p * 120.0) as u8;
            }
        }
        let vfull = vgrad.resized(w, h);
        stage.draw(&vfull, 0, 0, 1.0);
        Some(stage)
    }

    /// Etapa de fondo de una foto: recortada a la región y con veladuras para
    /// que el nombre y la época se lean sobre cualquier foto.
    fn rb_stage(&self, image: &Raster, region: Pixels) -> Option<Raster> {
        let mut stage = self.build_artwork_from(Some(image), region)?;
        // Veladuras como gradientes redimensionados: la interpolación bicúbica
        // de `resized` suaviza el alfa en vez de marcar bandas sobre zonas
        // planas de la foto.
        let (w, h) = (region.w as u32, region.h as u32);
        if w > 0 && h > 0 {
            let mut vgrad = Raster::new(1, 256);
            {
                let data = vgrad.pixmap.data_mut();
                for i in 0..256usize {
                    // Solo el 40 % inferior oscurece, con curva cuadrática.
                    let p = ((i as f32 - 153.0) / 102.0).clamp(0.0, 1.0);
                    data[i * 4 + 3] = (p * p * 175.0) as u8;
                }
            }
            let vfull = vgrad.resized(w, h);
            stage.draw(&vfull, 0, 0, 1.0);

            let mut hgrad = Raster::new(256, 1);
            {
                let data = hgrad.pixmap.data_mut();
                for i in 0..256usize {
                    let p = i as f32 / 255.0;
                    data[i * 4 + 3] = ((1.0 - p) * 130.0) as u8;
                }
            }
            // El gradiente horizontal solo cubre el 55 % izquierdo: se recorta
            // del lienzo escalado completo apagando el resto.
            let mut hfull = hgrad.resized(w, h);
            {
                let cut = (w as f32 * 0.55) as usize;
                let data = hfull.pixmap.data_mut();
                for yy in 0..h as usize {
                    for xx in cut..w as usize {
                        data[(yy * w as usize + xx) * 4 + 3] = 0;
                    }
                }
            }
            stage.draw(&hfull, 0, 0, 1.0);
        }
        Some(stage)
    }

    /// Compone un fotograma de la rockola: foto de época/fallback con fundido en los
    /// bordes, nombre y época, índice, mosaico y reproductor. La letra no
    /// existe en esta plantilla; el índice es su única lista.
    fn compose_rockola(&mut self, t_ms: i64) -> &Raster {
        self.canvas.copy_from(&self.board);

        // Instantanea de lo que este fotograma necesita (arcos baratos): el
        // estado vive en self y el lienzo se dibuja con &mut self abajo.
        struct Snap {
            stage_out: Option<Arc<Raster>>,
            stage_in: Option<Arc<Raster>>,
            fade_p: f32,
            display: usize,
            current: Option<usize>,
            seg_start: i64,
            seg_end: i64,
            name: Option<Arc<Raster>>,
            era: Option<Arc<Raster>>,
            fading: bool,
            name_out: Option<Arc<Raster>>,
            era_out: Option<Arc<Raster>>,
            player_out_title: Option<Arc<Raster>>,
            player_out_artist: Option<Arc<Raster>>,
            mini_out: Option<Arc<Raster>>,
            rows: Vec<RockolaRowArt>,
            albums: Vec<RockolaAlbumArt>,
            seg_album: Vec<usize>,
            mini: Option<Arc<Raster>>,
        }
        let snap = {
            let st = self.rockola.as_ref().expect("rockola adjunta");
            let display = rb_display_segment(&st.segments, t_ms);
            let current = rb_current_segment(&st.segments, t_ms);
            let cue_now = rb_cue_at(&st.cues, t_ms);
            let stage_of = |key: (u8, usize)| -> Option<Arc<Raster>> {
                match key {
                    (0, i) => st.cue_stages.get(i).cloned().flatten(),
                    (1, i) => st.segment_stages.get(i).cloned().flatten(),
                    _ => None,
                }
            };
            let key_now = rb_source_key(&st.segments, &st.cues, t_ms);
            let mut boundaries: Vec<i64> = Vec::new();
            for s in &st.segments {
                if s.start_ms > 0 {
                    boundaries.push(s.start_ms);
                }
            }
            for c in &st.cues {
                if c.start_ms > 0 {
                    boundaries.push(c.start_ms);
                }
            }
            let mut stage_out = None;
            let mut stage_in = stage_of(key_now);
            let mut fade_p = 1.0f32;
            let mut fading = false;
            let mut name_out: Option<Arc<Raster>> = None;
            let mut era_out: Option<Arc<Raster>> = None;
            let mut player_out_title: Option<Arc<Raster>> = None;
            let mut player_out_artist: Option<Arc<Raster>> = None;
            let mut mini_out: Option<Arc<Raster>> = None;
            if st.fade_ms > 0 {
                let half = st.fade_ms / 2;
                let name_key_of = |seg_idx: usize| -> String {
                    st.segments
                        .get(seg_idx)
                        .and_then(|s| clean(&s.artist).or_else(|| clean(&s.title)))
                        .unwrap_or("")
                        .to_string()
                };
                for b in boundaries {
                    if t_ms >= b - half && t_ms < b + half {
                        let before = rb_source_key(&st.segments, &st.cues, b - 1);
                        let after = rb_source_key(&st.segments, &st.cues, b);
                        let cue_before = rb_cue_at(&st.cues, b - 1);
                        let cue_after = rb_cue_at(&st.cues, b);
                        let disp_before = rb_display_segment(&st.segments, b - 1);
                        let disp_after = rb_display_segment(&st.segments, b);
                        let name_before = name_key_of(disp_before);
                        let name_after = name_key_of(disp_after);
                        if before != after
                            || cue_before != cue_after
                            || name_before != name_after
                            || disp_before != disp_after
                        {
                            fading = true;
                            stage_out = stage_of(before);
                            stage_in = stage_of(after);
                            fade_p =
                                ((t_ms - (b - half)) as f32 / st.fade_ms as f32).clamp(0.0, 1.0);
                            era_out =
                                cue_before.and_then(|i| st.era_arts.get(i).cloned().flatten());
                            name_out = st.name_arts.get(&name_before).cloned().flatten();
                            if let Some(row) = st.rows.get(disp_before) {
                                player_out_title = row.player_title.clone();
                                player_out_artist = row.player_artist.clone();
                            }
                            mini_out = st.mini_covers.get(disp_before).cloned().flatten();
                        }
                        break;
                    }
                }
            }
            let seg = st.segments.get(display);
            let name_key = seg
                .and_then(|s| clean(&s.artist).or_else(|| clean(&s.title)))
                .unwrap_or("")
                .to_string();
            Snap {
                stage_out,
                stage_in,
                fade_p,
                display,
                current,
                seg_start: seg.map(|s| s.start_ms).unwrap_or(0),
                seg_end: seg.map(|s| s.end_ms).unwrap_or(0),
                name: st.name_arts.get(&name_key).cloned().flatten(),
                era: cue_now.and_then(|i| st.era_arts.get(i).cloned().flatten()),
                fading,
                name_out,
                era_out,
                player_out_title,
                player_out_artist,
                mini_out,
                rows: st.rows.clone(),
                albums: st.albums.clone(),
                seg_album: st.seg_album.clone(),
                mini: st.mini_covers.get(display).cloned().flatten(),
            }
        };

        let photo_region = self.rb_photo_region.unwrap_or(Pixels {
            x: 0.0,
            y: 0.0,
            w: self.spec.width as f32,
            h: self.spec.height as f32,
        });
        if let Some(out) = &snap.stage_out {
            self.canvas
                .draw(out, photo_region.x as i32, photo_region.y as i32, 1.0);
        }
        if let Some(incoming) = &snap.stage_in {
            let opacity = if snap.fading { snap.fade_p } else { 1.0 };
            self.canvas.draw(
                incoming,
                photo_region.x as i32,
                photo_region.y as i32,
                opacity,
            );
        }

        self.draw_corner_wordmark();

        if let (Some(region), Some(name)) = (self.rb_name_region, &snap.name) {
            let y = (region.y + (region.h - name.height() as f32) / 2.0) as i32;
            if snap.fading {
                if let Some(out) = &snap.name_out {
                    self.canvas.draw(out, region.x as i32, y, 1.0 - snap.fade_p);
                }
            }
            self.canvas.draw(
                name,
                region.x as i32,
                y,
                if snap.fading { snap.fade_p } else { 1.0 },
            );
        }
        if let (Some(region), Some(era)) = (self.rb_era_region, &snap.era) {
            let y = (region.y + (region.h - era.height() as f32) / 2.0) as i32;
            if snap.fading {
                if let Some(out) = &snap.era_out {
                    self.canvas.draw(out, region.x as i32, y, 1.0 - snap.fade_p);
                }
            }
            self.canvas.draw(
                era,
                region.x as i32,
                y,
                if snap.fading { snap.fade_p } else { 1.0 },
            );
        }

        // Índice de canciones.
        if let Some(region) = self.rb_index_region {
            let st = self.rockola.as_ref().expect("rockola adjunta");
            if let Some(header) = &st.index_header {
                self.canvas
                    .draw(header, region.x as i32, region.y as i32, 1.0);
            }
            let n = snap.rows.len().max(1);
            let (header_h, pitch, _ts, _as) = rb_index_layout(region, n);
            for (i, row) in snap.rows.iter().enumerate() {
                let y = region.y + header_h + i as f32 * pitch;
                let is_current = snap.current == Some(i);
                if is_current {
                    self.canvas.fill_rect(
                        region.x,
                        y - 3.0,
                        region.w,
                        pitch - 4.0,
                        [255, 255, 255, 46],
                    );
                    self.canvas.fill_rect(
                        region.x,
                        y - 3.0,
                        4.0,
                        pitch - 4.0,
                        [255, 255, 255, 230],
                    );
                    // Triángulo de reproducción de la fila activa, como en la
                    // referencia (sin él, la fila solo se distingue por el fondo).
                    let tri_h = pitch * 0.42;
                    let tri_w = tri_h * 0.85;
                    for row in 0..tri_h as i32 {
                        let mid = tri_h / 2.0;
                        let wdt = tri_w * (1.0 - (row as f32 - mid).abs() / mid.max(1.0));
                        self.canvas.fill_rect(
                            region.x + 14.0,
                            y + pitch * 0.29 + row as f32,
                            wdt.max(1.0),
                            1.0,
                            [255, 255, 255, 255],
                        );
                    }
                }
                let tx = region.x + 52.0;
                let title = if is_current {
                    &row.title_on
                } else {
                    &row.title_off
                };
                let artist = if is_current {
                    &row.artist_on
                } else {
                    &row.artist_off
                };
                if let Some(art) = title {
                    self.canvas.draw(art, tx as i32, y as i32, 1.0);
                }
                if let Some(art) = artist {
                    self.canvas
                        .draw(art, tx as i32, (y + pitch * 0.52) as i32, 1.0);
                }
                if let Some(art) = &row.duration {
                    self.canvas.draw(
                        art,
                        (region.x + region.w - 8.0 - art.width() as f32) as i32,
                        (y + pitch * 0.12) as i32,
                        1.0,
                    );
                }
            }
        }

        // Mosaico de álbumes.
        if let Some(region) = self.rb_mosaic_region {
            let (cols, tile, label_h, header_h, active_album, gap) = {
                let st = self.rockola.as_ref().expect("rockola adjunta");
                let hh = (region.h * 0.09).clamp(18.0, 32.0);
                let active = snap
                    .current
                    .or(Some(snap.display))
                    .and_then(|i| snap.seg_album.get(i).copied());
                (
                    st.grid_cols.max(1),
                    st.grid_tile,
                    st.grid_label_h,
                    hh,
                    active,
                    st.grid_gap,
                )
            };
            if let Some(st) = self.rockola.as_ref() {
                if let Some(header) = &st.mosaic_header {
                    self.canvas
                        .draw(header, region.x as i32, region.y as i32, 1.0);
                }
            }
            for (ai, album) in snap.albums.iter().enumerate() {
                let col = (ai % cols) as f32;
                let row = (ai / cols) as f32;
                let x = region.x + col * (tile + gap);
                let y = region.y + header_h + row * (tile + label_h + gap);
                let is_active = active_album == Some(ai);
                let art = if is_active { &album.color } else { &album.gray };
                if let Some(art) = art {
                    self.canvas.draw(art, x as i32, y as i32, 1.0);
                } else {
                    self.canvas.fill_rect(x, y, tile, tile, [70, 80, 92, 255]);
                }
                if is_active {
                    self.canvas.fill_rect(x, y, tile, 3.0, [255, 255, 255, 255]);
                    self.canvas
                        .fill_rect(x, y + tile - 3.0, tile, 3.0, [255, 255, 255, 255]);
                    self.canvas.fill_rect(x, y, 3.0, tile, [255, 255, 255, 255]);
                    self.canvas
                        .fill_rect(x + tile - 3.0, y, 3.0, tile, [255, 255, 255, 255]);
                }
                let label = if is_active {
                    &album.title_on
                } else {
                    &album.title_off
                };
                if let Some(art) = label {
                    self.canvas
                        .draw(art, x as i32, (y + tile + 4.0) as i32, 1.0);
                }
                if let Some(art) = &album.year {
                    let title_h = label
                        .as_ref()
                        .map(|a| a.height() as f32)
                        .unwrap_or(label_h * 0.55);
                    self.canvas
                        .draw(art, x as i32, (y + tile + 6.0 + title_h) as i32, 1.0);
                }
            }
        }

        // Reproductor inferior: barra fija, progreso de la canción actual.
        if let Some(region) = self.rb_player_region {
            let static_art = self
                .rockola
                .as_ref()
                .and_then(|st| st.player_static.clone());
            if let Some(art) = &static_art {
                self.canvas.draw(art, region.x as i32, region.y as i32, 1.0);
            } else {
                self.canvas
                    .fill_rect(region.x, region.y, region.w, region.h, [8, 22, 30, 242]);
            }
            let seg_len = (snap.seg_end - snap.seg_start).max(1);
            let elapsed = match snap.current {
                Some(_) => (t_ms - snap.seg_start).clamp(0, seg_len),
                None => {
                    if t_ms < snap.seg_start {
                        0
                    } else {
                        seg_len
                    }
                }
            };
            let progress = elapsed as f32 / seg_len as f32;
            self.canvas.fill_rect(
                region.x,
                region.y,
                region.w * progress,
                4.0,
                [255, 255, 255, 255],
            );
            if snap.fading {
                if let Some(out) = &snap.mini_out {
                    self.canvas.draw(
                        out,
                        (region.x + 28.0) as i32,
                        (region.y + (region.h - 64.0) / 2.0) as i32,
                        1.0 - snap.fade_p,
                    );
                }
            }
            if let Some(mini) = &snap.mini {
                self.canvas.draw(
                    mini,
                    (region.x + 28.0) as i32,
                    (region.y + (region.h - 64.0) / 2.0) as i32,
                    if snap.fading { snap.fade_p } else { 1.0 },
                );
            }
            if snap.fading {
                if let Some(art) = &snap.player_out_title {
                    self.canvas.draw(
                        art,
                        (region.x + 112.0) as i32,
                        (region.y + region.h * 0.18) as i32,
                        1.0 - snap.fade_p,
                    );
                }
                if let Some(art) = &snap.player_out_artist {
                    self.canvas.draw(
                        art,
                        (region.x + 112.0) as i32,
                        (region.y + region.h * 0.52) as i32,
                        1.0 - snap.fade_p,
                    );
                }
            }
            if let Some(row) = snap.rows.get(snap.display) {
                let opacity = if snap.fading { snap.fade_p } else { 1.0 };
                if let Some(art) = &row.player_title {
                    self.canvas.draw(
                        art,
                        (region.x + 112.0) as i32,
                        (region.y + region.h * 0.18) as i32,
                        opacity,
                    );
                }
                if let Some(art) = &row.player_artist {
                    self.canvas.draw(
                        art,
                        (region.x + 112.0) as i32,
                        (region.y + region.h * 0.52) as i32,
                        opacity,
                    );
                }
            }
            let times = format!("{}  {}", clock(elapsed), clock(seg_len));
            let times_art = match self
                .rockola
                .as_ref()
                .and_then(|st| st.times_cache.get(&times).cloned())
            {
                Some(cached) => Some(cached),
                None => {
                    let built = self
                        .editorial_text_art(&times, 26.0, 600, "#E8EEF2", 240.0)
                        .map(Arc::new);
                    if let (Some(st), Some(art)) = (self.rockola.as_mut(), &built) {
                        st.times_cache.insert(times.clone(), art.clone());
                    }
                    built
                }
            };
            if let Some(art) = &times_art {
                let x = region.x + region.w - 90.0 - art.width() as f32;
                let y = region.y + (region.h - art.height() as f32) / 2.0;
                self.canvas.draw(art, x as i32, y as i32, 0.95);
            }
        }

        &self.canvas
    }

    /// Prepara las piezas de la plantilla editorial de rockola: portada y
    /// vinilo, cabecera del centro con letra y metadatos del álbum, filas del
    /// listado y portadas de la pasarela.
    #[allow(clippy::too_many_arguments)]
    fn build_rockola_editorial(
        &self,
        segments: &[RockolaSegmentView],
        seg_album: &[usize],
        album_title: &[String],
        album_year: &[Option<i32>],
        album_first_art: &[Option<usize>],
        segment_artworks: &[Option<Vec<u8>>],
    ) -> RockolaEditorialState {
        let zero = Pixels {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        };
        let cover_region = self.ed_cover_region.unwrap_or(zero);
        let lyrics_region = self.ed_lyrics_region.unwrap_or(zero);
        let carousel_region = self.ed_carousel_region.unwrap_or(zero);
        let header_region = self.ed_header_region.unwrap_or(zero);
        let index_region = self.rb_index_region.unwrap_or(zero);

        let (carousel_slots, carousel_tile, carousel_gap) =
            ed_carousel_layout(carousel_region, album_title.len());
        let (title_size, meta_size, now_size, header_h) = ed_center_metrics(lyrics_region);
        let lyrics_w = lyrics_region.w.max(80.0);
        let lyrics_h = (lyrics_region.h - header_h - 6.0).max(40.0);
        let (row_h, row_title_size, row_num_size) = ed_index_metrics(index_region);

        let mut tracks = vec![0u32; album_title.len()];
        let mut total_ms = vec![0i64; album_title.len()];
        for (i, &ai) in seg_album.iter().enumerate() {
            if let (Some(seg), Some(count)) = (segments.get(i), tracks.get_mut(ai)) {
                *count += 1;
                total_ms[ai] += (seg.end_ms - seg.start_ms).max(0);
            }
        }
        let decode = |bytes: &[u8]| Raster::from_image_bytes(bytes).ok();
        let mut albums = Vec::with_capacity(album_title.len());
        for idx in 0..album_title.len() {
            let bytes = album_first_art
                .get(idx)
                .and_then(|o| *o)
                .and_then(|si| segment_artworks.get(si).and_then(|o| o.as_deref()));
            let image = bytes.and_then(decode);
            let large = image
                .as_ref()
                .and_then(|img| self.build_artwork_from(Some(img), cover_region))
                .map(Arc::new);
            let carousel = image
                .as_ref()
                .and_then(|img| {
                    self.build_artwork_from(
                        Some(img),
                        Pixels {
                            x: 0.0,
                            y: 0.0,
                            w: carousel_tile,
                            h: carousel_tile,
                        },
                    )
                })
                .map(Arc::new);
            let carousel_gray = carousel
                .clone()
                .map(|art| Arc::new(to_grayscale(art.as_ref())));
            let title = self
                .editorial_text_art(
                    album_title.get(idx).map(String::as_str).unwrap_or(""),
                    title_size,
                    700,
                    "#2A1F1E",
                    lyrics_w,
                )
                .map(Arc::new);
            let meta_text = ed_album_meta(
                album_year.get(idx).copied().flatten(),
                tracks.get(idx).copied().unwrap_or(0),
                total_ms.get(idx).copied().unwrap_or(0),
            );
            let meta = self
                .editorial_text_art(&meta_text, meta_size, 500, "#7D6964", lyrics_w)
                .map(Arc::new);
            albums.push(RockolaEditorialAlbum {
                large,
                carousel,
                carousel_gray,
                title,
                meta,
            });
        }

        let gutter = (row_h * 0.62).max(18.0);
        let mut segment_arts = Vec::with_capacity(segments.len());
        for (i, seg) in segments.iter().enumerate() {
            let lyrics = self
                .build_ed_lyrics_art(&seg.lyrics, lyrics_w, lyrics_h)
                .map(Arc::new);
            let title_text = clean(&seg.title).unwrap_or("");
            let now_playing = self
                .editorial_text_art(
                    title_text,
                    now_size,
                    600,
                    "#3C2E2C",
                    (lyrics_w - now_size * 1.6).max(60.0),
                )
                .map(Arc::new);
            let row_title_text = clean(&seg.title)
                .or_else(|| {
                    seg_album
                        .get(i)
                        .and_then(|ai| album_title.get(*ai))
                        .map(String::as_str)
                })
                .unwrap_or("");
            let dur_text = clock(seg.end_ms - seg.start_ms);
            let build_row = |active: bool| -> Arc<Raster> {
                let title_color = if active { "#2B2020" } else { "#5A4946" };
                let side_color = if active { "#3B2D2B" } else { "#927F7B" };
                let weight = if active { 700 } else { 500 };
                let num_art = self.editorial_text_art(
                    &(i + 1).to_string(),
                    row_num_size,
                    weight,
                    side_color,
                    gutter,
                );
                let dur_art = self.editorial_text_art(
                    &dur_text,
                    row_num_size,
                    if active { 600 } else { 500 },
                    side_color,
                    row_h * 1.9,
                );
                let dur_w = dur_art.as_ref().map(|a| a.width() as f32).unwrap_or(0.0);
                let title_max = (index_region.w - gutter - dur_w - 10.0).max(40.0);
                let title_art = self.editorial_text_art(
                    row_title_text,
                    row_title_size,
                    weight,
                    title_color,
                    title_max,
                );
                let w = index_region.w.ceil().max(1.0) as u32;
                let h = row_h.ceil().max(1.0) as u32;
                let mut art = Raster::new(w, h);
                if let Some(num) = &num_art {
                    let y = ((row_h - num.height() as f32) * 0.5).round().max(0.0);
                    art.draw(num, 0, y as i32, 1.0);
                }
                if let Some(title) = &title_art {
                    let y = ((row_h - title.height() as f32) * 0.5).round().max(0.0);
                    art.draw(title, gutter.round() as i32, y as i32, 1.0);
                }
                if let Some(dur) = &dur_art {
                    let x = (index_region.w - dur.width() as f32).max(0.0);
                    let y = ((row_h - dur.height() as f32) * 0.5).round().max(0.0);
                    art.draw(dur, x.round() as i32, y as i32, 1.0);
                }
                Arc::new(art)
            };
            segment_arts.push(RockolaEditorialSegment {
                lyrics,
                now_playing,
                row_on: Some(build_row(true)),
                row_off: Some(build_row(false)),
            });
        }

        let header_size = (header_region.h * 0.56).clamp(16.0, 30.0);
        let small = (header_region.h * 0.40).clamp(11.0, 21.0);
        let mut artist_headers: HashMap<String, Option<Arc<Raster>>> = HashMap::new();
        for seg in segments {
            let key = clean(&seg.artist)
                .or_else(|| clean(&seg.title))
                .unwrap_or("")
                .to_string();
            if let std::collections::hash_map::Entry::Vacant(entry) =
                artist_headers.entry(key.clone())
            {
                let art = self
                    .editorial_text_art(&key, header_size, 700, "#2A1F1E", header_region.w * 0.28)
                    .map(Arc::new);
                entry.insert(art);
            }
        }
        let nav: Vec<Arc<Raster>> = ["Biography", "Albums"]
            .iter()
            .filter_map(|text| {
                self.editorial_text_art(text, small, 500, "#9B8782", header_region.w * 0.2)
                    .map(Arc::new)
            })
            .collect();
        let right_link = self
            .editorial_text_art("Rockola →", small, 600, "#2A1F1E", header_region.w * 0.3)
            .map(Arc::new);
        let empty_lyrics = self
            .editorial_text_art("Sin letra disponible", now_size, 500, "#8B7773", lyrics_w)
            .map(Arc::new);

        // Vinilo negro con surcos, del tamaño de la portada; se dibuja detrás
        // de la portada y asoma por la derecha.
        let vinyl = {
            let size = (cover_region.w * 0.98).round().max(24.0) as u32;
            let r = size as f32 / 2.0 - 1.0;
            let mut grooves = String::new();
            for k in 0..9 {
                let rr = r * (0.40 + 0.065 * k as f32);
                let sw = (size as f32 * 0.0022).max(1.0);
                grooves.push_str(&format!(
                    "<circle cx=\"{c}\" cy=\"{c}\" r=\"{rr:.1}\" fill=\"none\" stroke=\"#454246\" stroke-opacity=\"0.42\" stroke-width=\"{sw:.1}\"/>",
                    c = size as f32 / 2.0
                ));
            }
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}">
  <defs>
    <radialGradient id="vinyl" cx="50%" cy="50%" r="50%">
      <stop offset="0" stop-color="#242225"/>
      <stop offset="0.72" stop-color="#19181A"/>
      <stop offset="1" stop-color="#0F0E10"/>
    </radialGradient>
  </defs>
  <circle cx="{c}" cy="{c}" r="{r}" fill="url(#vinyl)"/>
  <circle cx="{c}" cy="{c}" r="{r}" fill="none" stroke="#2E2C30" stroke-width="{outer:.1}"/>
  <circle cx="{c}" cy="{c}" r="{inner_r:.1}" fill="#2A2629" stroke="#3A3538" stroke-width="{sw:.1}"/>
  <circle cx="{c}" cy="{c}" r="{label_r:.1}" fill="#4D3B39"/>
  {grooves}
  <path d="M {x1:.1} {y1:.1} A {r} {r} 0 0 1 {x2:.1} {y2:.1}" fill="none" stroke="#FFFFFF" stroke-opacity="0.10" stroke-width="{sheen:.1}"/>
</svg>"##,
                c = size as f32 / 2.0,
                outer = (size as f32 * 0.012).max(1.5),
                inner_r = r * 0.36,
                label_r = r * 0.30,
                sw = (size as f32 * 0.004).max(1.0),
                sheen = (size as f32 * 0.02).max(2.0),
                x1 = size as f32 * 0.58,
                y1 = size as f32 * 0.15,
                x2 = size as f32 * 0.88,
                y2 = size as f32 * 0.42,
            );
            rasterize(&self.fonts, &svg).ok().map(Arc::new)
        };

        RockolaEditorialState {
            albums,
            segments: segment_arts,
            vinyl,
            nav,
            right_link,
            artist_headers,
            empty_lyrics,
            carousel_slots,
            carousel_tile,
            carousel_gap,
        }
    }

    /// Letra completa de una canción ya compuesta en uno o dos columnas, con
    /// el tamaño de fuente ajustado al alto disponible.
    fn build_ed_lyrics_art(&self, lines: &[String], max_w: f32, max_h: f32) -> Option<Raster> {
        let clean_lines: Vec<&str> = lines
            .iter()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .collect();
        if clean_lines.is_empty() || max_w < 40.0 || max_h < 30.0 {
            return None;
        }
        let family = font_family(&self.lyric_font.family);
        let line_factor = 1.42;
        let col_gap = (max_w * 0.07).max(16.0);
        let max_size = (max_w * 0.052).clamp(18.0, 26.0);
        let mut chosen: Option<(f32, usize, Vec<String>, bool)> = None;
        'cols: for cols in [1usize, 2] {
            let col_w = if cols == 1 {
                max_w
            } else {
                (max_w - col_gap) / 2.0
            };
            let min_size = if cols == 1 { 13.5 } else { 12.0 };
            let mut size = max_size;
            loop {
                let avg = (size * 0.54).max(1.0);
                let max_chars = ((col_w / avg).floor() as usize).max(8);
                let mut wrapped: Vec<String> = Vec::new();
                for line in &clean_lines {
                    wrapped.extend(wrap_ed_line(line, max_chars));
                }
                let line_h = size * line_factor;
                let usable_h = (max_h - size * 0.5).max(line_h);
                let capacity = ((usable_h / line_h).floor() as usize).max(1) * cols;
                if wrapped.len() <= capacity {
                    chosen = Some((size, cols, wrapped, false));
                    break 'cols;
                }
                if size <= min_size + 0.01 {
                    if cols == 1 {
                        break;
                    }
                    let mut trimmed = wrapped;
                    trimmed.truncate(capacity);
                    if let Some(last) = trimmed.last_mut() {
                        if !last.ends_with('…') {
                            last.push('…');
                        }
                    }
                    chosen = Some((size, cols, trimmed, true));
                    break 'cols;
                }
                size = (size - 0.5).max(min_size);
            }
        }
        let (size, cols, wrapped, _) = chosen?;
        let line_h = size * line_factor;
        let per_col = wrapped.len().div_ceil(cols).max(1);
        let rows = wrapped.len().min(per_col);
        let svg_w = max_w.ceil().max(1.0) as u32;
        let svg_h = (rows as f32 * line_h + size * 0.5)
            .ceil()
            .min(max_h.ceil().max(1.0)) as u32;
        let mut body = String::new();
        let col_gap_px = (max_w * 0.07).max(16.0);
        let col_w = if cols == 1 {
            max_w
        } else {
            (max_w - col_gap_px) / 2.0
        };
        for (ci, chunk) in wrapped.chunks(per_col).enumerate().take(cols) {
            let x = ci as f32 * (col_w + col_gap_px) + 1.0;
            for (li, line) in chunk.iter().enumerate() {
                let y = size * 0.95 + li as f32 * line_h;
                body.push_str(&format!(
                    "<text x=\"{x:.1}\" y=\"{y:.1}\" font-family=\"{family}\" font-weight=\"500\" font-size=\"{size:.1}\" letter-spacing=\"0.2\" fill=\"#3A2D2B\">{}</text>\n",
                    escape_xml(line)
                ));
            }
        }
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{svg_w}" height="{svg_h}">
{body}</svg>"##
        );
        rasterize(&self.fonts, &svg).ok()
    }

    /// Compone un fotograma de la plantilla de perfil: foto del artista a la
    /// izquierda, nombre superpuesto, pestañas y listado de canciones arriba a
    /// la derecha, mosaico de álbumes abajo a la derecha y reproductor
    /// inferior. Los indicadores activos son función pura de `t_ms` sobre la
    /// misma programación de segmentos; al cambiar de tema se trasladan con un
    /// ease corto, nunca con un bucle independiente.
    fn compose_rockola_perfil(&mut self, t_ms: i64) -> &Raster {
        const FOCUS_MS: i64 = 280;
        self.canvas.copy_from(&self.board);

        struct Snap {
            stage_out: Option<Arc<Raster>>,
            stage_in: Option<Arc<Raster>>,
            fade_p: f32,
            fading: bool,
            active: usize,
            current: Option<usize>,
            prev_active: usize,
            blend: f32,
            seg_start: i64,
            seg_end: i64,
            name: Option<Arc<Raster>>,
            name_shadow: Option<Arc<Raster>>,
            name_out: Option<Arc<Raster>>,
            name_shadow_out: Option<Arc<Raster>>,
            era: Option<Arc<Raster>>,
            era_out: Option<Arc<Raster>>,
            mini_out: Option<Arc<Raster>>,
            mini: Option<Arc<Raster>>,
            rows: Vec<RockolaRowArt>,
            albums: Vec<RockolaAlbumArt>,
            seg_album: Vec<usize>,
            row_numbers: Vec<Option<Arc<Raster>>>,
            tabs: Vec<Arc<Raster>>,
            index_header: Option<Arc<Raster>>,
            mosaic_header: Option<Arc<Raster>>,
            player_static: Option<Arc<Raster>>,
            mini_size: f32,
            grid_cols: usize,
            grid_tile: f32,
            grid_label_h: f32,
            grid_gap: f32,
        }

        let snap = {
            let st = self.rockola.as_ref().expect("rockola adjunta");
            let active = rb_display_segment(&st.segments, t_ms);
            let current = rb_current_segment(&st.segments, t_ms);
            let cue_now = rb_cue_at(&st.cues, t_ms);
            let seg = st.segments.get(active);
            let active_start = seg.map(|s| s.start_ms).unwrap_or(0);
            let mut prev_active = active;
            let mut blend = 1.0f32;
            if active_start > 0 && t_ms >= active_start && t_ms < active_start + FOCUS_MS {
                let prev = rb_display_segment(&st.segments, active_start - 1);
                if prev != active {
                    prev_active = prev;
                    let p = ((t_ms - active_start) as f32 / FOCUS_MS as f32).clamp(0.0, 1.0);
                    blend = p * p * (3.0 - 2.0 * p);
                }
            }
            let stage_of = |key: (u8, usize)| -> Option<Arc<Raster>> {
                match key {
                    (0, i) => st.cue_stages.get(i).cloned().flatten(),
                    (1, i) => st.segment_stages.get(i).cloned().flatten(),
                    _ => None,
                }
            };
            let key_now = rb_source_key(&st.segments, &st.cues, t_ms);
            let mut boundaries: Vec<i64> = Vec::new();
            for s in &st.segments {
                if s.start_ms > 0 {
                    boundaries.push(s.start_ms);
                }
            }
            for c in &st.cues {
                if c.start_ms > 0 {
                    boundaries.push(c.start_ms);
                }
            }
            let mut stage_out = None;
            let mut stage_in = stage_of(key_now);
            let mut fade_p = 1.0f32;
            let mut fading = false;
            let mut name_out: Option<Arc<Raster>> = None;
            let mut name_shadow_out: Option<Arc<Raster>> = None;
            let mut era_out: Option<Arc<Raster>> = None;
            let mut mini_out: Option<Arc<Raster>> = None;
            if st.fade_ms > 0 {
                let half = st.fade_ms / 2;
                let name_key_of = |seg_idx: usize| -> String {
                    st.segments
                        .get(seg_idx)
                        .and_then(|s| clean(&s.artist).or_else(|| clean(&s.title)))
                        .unwrap_or("")
                        .to_string()
                };
                for b in boundaries {
                    if t_ms >= b - half && t_ms < b + half {
                        let before = rb_source_key(&st.segments, &st.cues, b - 1);
                        let after = rb_source_key(&st.segments, &st.cues, b);
                        let cue_before = rb_cue_at(&st.cues, b - 1);
                        let cue_after = rb_cue_at(&st.cues, b);
                        let disp_before = rb_display_segment(&st.segments, b - 1);
                        let disp_after = rb_display_segment(&st.segments, b);
                        let name_before = name_key_of(disp_before);
                        let name_after = name_key_of(disp_after);
                        if before != after
                            || cue_before != cue_after
                            || name_before != name_after
                            || disp_before != disp_after
                        {
                            fading = true;
                            stage_out = stage_of(before);
                            stage_in = stage_of(after);
                            fade_p =
                                ((t_ms - (b - half)) as f32 / st.fade_ms as f32).clamp(0.0, 1.0);
                            era_out =
                                cue_before.and_then(|i| st.era_arts.get(i).cloned().flatten());
                            name_out = st.name_arts.get(&name_before).cloned().flatten();
                            name_shadow_out = st.name_shadows.get(&name_before).cloned().flatten();
                            mini_out = st.mini_covers.get(disp_before).cloned().flatten();
                        }
                        break;
                    }
                }
            }
            let name_key = seg
                .and_then(|s| clean(&s.artist).or_else(|| clean(&s.title)))
                .unwrap_or("")
                .to_string();
            Snap {
                stage_out,
                stage_in,
                fade_p,
                fading,
                active,
                current,
                prev_active,
                blend,
                seg_start: seg.map(|s| s.start_ms).unwrap_or(0),
                seg_end: seg.map(|s| s.end_ms).unwrap_or(0),
                name: st.name_arts.get(&name_key).cloned().flatten(),
                name_shadow: st.name_shadows.get(&name_key).cloned().flatten(),
                name_out,
                name_shadow_out,
                era: cue_now.and_then(|i| st.era_arts.get(i).cloned().flatten()),
                era_out,
                mini_out,
                mini: st.mini_covers.get(active).cloned().flatten(),
                rows: st.rows.clone(),
                albums: st.albums.clone(),
                seg_album: st.seg_album.clone(),
                row_numbers: st.row_numbers.clone(),
                tabs: st.tabs.clone(),
                index_header: st.index_header.clone(),
                mosaic_header: st.mosaic_header.clone(),
                player_static: st.player_static.clone(),
                mini_size: st.mini_size,
                grid_cols: st.grid_cols.max(1),
                grid_tile: st.grid_tile,
                grid_label_h: st.grid_label_h,
                grid_gap: st.grid_gap,
            }
        };

        // Foto del artista a la izquierda, con fundido en los bordes de época.
        let photo_region = self.rb_photo_region.unwrap_or(Pixels {
            x: 0.0,
            y: 0.0,
            w: self.spec.width as f32,
            h: self.spec.height as f32,
        });
        match (&snap.stage_out, &snap.stage_in) {
            (Some(out), Some(incoming)) => {
                self.canvas
                    .draw(out, photo_region.x as i32, photo_region.y as i32, 1.0);
                let opacity = if snap.fading { snap.fade_p } else { 1.0 };
                self.canvas.draw(
                    incoming,
                    photo_region.x as i32,
                    photo_region.y as i32,
                    opacity,
                );
            }
            (Some(out), None) => {
                if snap.fading {
                    self.canvas.draw(
                        out,
                        photo_region.x as i32,
                        photo_region.y as i32,
                        1.0 - snap.fade_p,
                    );
                }
            }
            (None, Some(incoming)) => {
                let opacity = if snap.fading { snap.fade_p } else { 1.0 };
                self.canvas.draw(
                    incoming,
                    photo_region.x as i32,
                    photo_region.y as i32,
                    opacity,
                );
            }
            (None, None) => {}
        }

        // Pestañas sobre el panel derecho.
        if let Some(region) = self.rb_index_region {
            if !snap.tabs.is_empty() {
                let tab_y = (self.spec.height as f32 * 0.032) as i32;
                let fractions = [0.03, 0.27, 0.51, 0.75];
                for (i, tab) in snap.tabs.iter().enumerate() {
                    let x = region.x + region.w * fractions.get(i).copied().unwrap_or(0.0);
                    let opacity = if i == 0 { 1.0 } else { 0.8 };
                    self.canvas.draw(tab, x as i32, tab_y, opacity);
                }
                if let Some(first) = snap.tabs.first() {
                    let underline_y = tab_y + first.height() as i32 + 9;
                    self.canvas.fill_rect(
                        region.x + region.w * fractions[0],
                        underline_y as f32,
                        first.width() as f32,
                        2.0,
                        [255, 255, 255, 240],
                    );
                }
                let dot_x = region.x + region.w - 6.0;
                let dot_y = tab_y as f32 + 3.0;
                for k in 0..3 {
                    self.canvas.fill_rect(
                        dot_x,
                        dot_y + k as f32 * 6.0,
                        3.5,
                        3.5,
                        [255, 255, 255, 150],
                    );
                }
            }
        }

        // Nombre grande del artista y rótulo de época.
        if let (Some(region), Some(name)) = (self.rb_name_region, &snap.name) {
            let y = (region.y + (region.h - name.height() as f32) / 2.0) as i32;
            let x = region.x as i32;
            let shadow_offset = (self.spec.width as f32 * 0.0018).round().max(1.0) as i32;
            if snap.fading {
                if let Some(out) = &snap.name_out {
                    if let Some(shadow) = &snap.name_shadow_out {
                        self.canvas.draw(
                            shadow,
                            x + shadow_offset,
                            y + shadow_offset,
                            (1.0 - snap.fade_p) * 0.42,
                        );
                    }
                    self.canvas.draw(out, x, y, 1.0 - snap.fade_p);
                }
            }
            let opacity = if snap.fading { snap.fade_p } else { 1.0 };
            if let Some(shadow) = &snap.name_shadow {
                self.canvas
                    .draw(shadow, x + shadow_offset, y + shadow_offset, opacity * 0.42);
            }
            self.canvas.draw(name, x, y, opacity);
        }
        if let (Some(region), Some(era)) = (self.rb_era_region, &snap.era) {
            let y = (region.y + (region.h - era.height() as f32) / 2.0) as i32;
            if snap.fading {
                if let Some(out) = &snap.era_out {
                    self.canvas.draw(out, region.x as i32, y, 1.0 - snap.fade_p);
                }
            }
            self.canvas.draw(
                era,
                region.x as i32,
                y,
                if snap.fading { snap.fade_p } else { 1.0 },
            );
        }

        // Listado de canciones populares con la fila activa deslizándose.
        if let Some(region) = self.rb_index_region {
            if let Some(header) = &snap.index_header {
                let header_h = (region.h * 0.07).clamp(24.0, 36.0);
                let hy = region.y + (header_h - header.height() as f32) / 2.0;
                self.canvas.draw(header, region.x as i32, hy as i32, 0.95);
            }
            let n = snap.rows.len().max(1);
            let (header_h, pitch, _ts, _as) = rp_index_layout(region, n);
            let row_y = |i: usize| region.y + header_h + i as f32 * pitch;
            let band_top = row_y(snap.prev_active)
                + (row_y(snap.active) - row_y(snap.prev_active)) * snap.blend;
            let band_h = (pitch - 4.0).max(18.0);
            fill_round_rect(
                &mut self.canvas,
                region.x - 10.0,
                band_top - 3.0,
                region.w + 20.0,
                band_h,
                (pitch * 0.12).clamp(6.0, 12.0),
                [8, 28, 46, 150],
            );
            // Triángulo de reproducción sobre la fila activa.
            let tri_h = (pitch * 0.28).clamp(12.0, 26.0);
            let tri_w = tri_h * 0.8;
            let tri_center = band_top + pitch * 0.36;
            let tri_y = tri_center - tri_h / 2.0;
            for row in 0..tri_h.max(1.0) as i32 {
                let mid = tri_h / 2.0;
                let wdt = tri_w * (1.0 - (row as f32 - mid).abs() / mid.max(1.0)).clamp(0.0, 1.0);
                self.canvas.fill_rect(
                    region.x + 13.0,
                    tri_y + row as f32,
                    wdt.max(1.0),
                    1.0,
                    [255, 255, 255, 250],
                );
            }
            for (i, row) in snap.rows.iter().enumerate() {
                let y = row_y(i);
                let weight = if i == snap.active {
                    snap.blend
                } else if snap.prev_active != snap.active && i == snap.prev_active {
                    1.0 - snap.blend
                } else {
                    0.0
                };
                if let Some(art) = snap.row_numbers.get(i).and_then(|o| o.as_ref()) {
                    self.canvas.draw(
                        art,
                        (region.x + 12.0) as i32,
                        (y + pitch * 0.12) as i32,
                        (1.0 - weight) * 0.92,
                    );
                }
                let tx = (region.x + 52.0) as i32;
                if let Some(art) = &row.title_off {
                    self.canvas.draw(art, tx, y as i32, 1.0);
                }
                if weight > 0.001 {
                    if let Some(art) = &row.title_on {
                        self.canvas.draw(art, tx, y as i32, weight);
                    }
                }
                let ay = y + pitch * 0.52;
                if let Some(art) = &row.artist_off {
                    self.canvas.draw(art, tx, ay as i32, 1.0);
                }
                if weight > 0.001 {
                    if let Some(art) = &row.artist_on {
                        self.canvas.draw(art, tx, ay as i32, weight);
                    }
                }
                if let Some(art) = &row.duration {
                    let dx = region.x + region.w - 30.0 - art.width() as f32;
                    self.canvas
                        .draw(art, dx as i32, (y + pitch * 0.12) as i32, 0.95);
                }
                let dot_alpha = if weight > 0.5 { 195 } else { 115 };
                for k in 0..3 {
                    self.canvas.fill_rect(
                        region.x + region.w - 10.0,
                        y + pitch * 0.14 + k as f32 * 6.0,
                        3.5,
                        3.5,
                        [255, 255, 255, dot_alpha],
                    );
                }
            }
        }

        // Mosaico de álbumes: todas las portadas visibles; solo la del álbum
        // activo va a color y con marco blanco.
        if let Some(region) = self.rb_mosaic_region {
            let header_h = (region.h * 0.09).clamp(18.0, 32.0);
            if let Some(header) = &snap.mosaic_header {
                let hy = region.y + (header_h - header.height() as f32) / 2.0;
                self.canvas.draw(header, region.x as i32, hy as i32, 0.95);
            }
            let old_album = snap.seg_album.get(snap.prev_active).copied();
            let new_album = snap.seg_album.get(snap.active).copied();
            let factor = |ai: usize| -> f32 {
                if old_album == new_album {
                    return if new_album == Some(ai) { 1.0 } else { 0.0 };
                }
                let mut k = 0.0;
                if old_album == Some(ai) {
                    k += 1.0 - snap.blend;
                }
                if new_album == Some(ai) {
                    k += snap.blend;
                }
                k.clamp(0.0, 1.0)
            };
            let tile = snap.grid_tile;
            let label_h = snap.grid_label_h;
            let gap = snap.grid_gap;
            for (ai, album) in snap.albums.iter().enumerate() {
                let col = (ai % snap.grid_cols) as f32;
                let row = (ai / snap.grid_cols) as f32;
                let x = region.x + col * (tile + gap);
                let y = region.y + header_h + row * (tile + label_h + gap);
                let k = factor(ai);
                if let Some(gray) = &album.gray {
                    self.canvas.draw(gray, x as i32, y as i32, 1.0);
                } else {
                    self.canvas.fill_rect(x, y, tile, tile, [56, 84, 106, 255]);
                }
                if k > 0.001 {
                    if let Some(color) = &album.color {
                        self.canvas.draw(color, x as i32, y as i32, k);
                    }
                    let alpha = (255.0 * k).round().clamp(0.0, 255.0) as u8;
                    let border = [255, 255, 255, alpha];
                    self.canvas.fill_rect(x, y, tile, 3.0, border);
                    self.canvas.fill_rect(x, y + tile - 3.0, tile, 3.0, border);
                    self.canvas.fill_rect(x, y, 3.0, tile, border);
                    self.canvas.fill_rect(x + tile - 3.0, y, 3.0, tile, border);
                }
                let label_y = y + tile + 6.0;
                if let Some(art) = &album.title_off {
                    self.canvas.draw(art, x as i32, label_y as i32, 1.0);
                }
                if k > 0.001 {
                    if let Some(art) = &album.title_on {
                        self.canvas.draw(art, x as i32, label_y as i32, k);
                    }
                }
                if let Some(art) = &album.year {
                    let title_h = album
                        .title_off
                        .as_ref()
                        .map(|a| a.height() as f32)
                        .unwrap_or(label_h * 0.55);
                    self.canvas
                        .draw(art, x as i32, (label_y + title_h + 2.0) as i32, 0.9);
                }
            }
        }

        // Reproductor inferior: misma lógica de tiempo y progreso que R-B,
        // con la barra oscura y la portada un poco más grande de la referencia.
        if let Some(region) = self.rb_player_region {
            if let Some(art) = &snap.player_static {
                self.canvas.draw(art, region.x as i32, region.y as i32, 1.0);
            } else {
                self.canvas
                    .fill_rect(region.x, region.y, region.w, region.h, [8, 22, 30, 242]);
            }
            let seg_len = (snap.seg_end - snap.seg_start).max(1);
            let elapsed = match snap.current {
                Some(_) => (t_ms - snap.seg_start).clamp(0, seg_len),
                None => {
                    if t_ms < snap.seg_start {
                        0
                    } else {
                        seg_len
                    }
                }
            };
            let progress = elapsed as f32 / seg_len as f32;
            self.canvas.fill_rect(
                region.x,
                region.y,
                region.w * progress,
                4.0,
                [255, 255, 255, 255],
            );
            let mini_y = (region.y + (region.h - snap.mini_size) / 2.0) as i32;
            let mini_x = (region.x + 24.0) as i32;
            if snap.fading {
                if let Some(out) = &snap.mini_out {
                    self.canvas.draw(out, mini_x, mini_y, 1.0 - snap.fade_p);
                }
            }
            if let Some(mini) = &snap.mini {
                self.canvas.draw(
                    mini,
                    mini_x,
                    mini_y,
                    if snap.fading { snap.fade_p } else { 1.0 },
                );
            }
            let tx = (region.x + 24.0 + snap.mini_size + 22.0) as i32;
            let title_y = (region.y + region.h * 0.17) as i32;
            let artist_y = (region.y + region.h * 0.53) as i32;
            // El título y el artista del reproductor cambian justo en el
            // borde: son el dato de la canción actual, no una capa de medios
            // que deba quedar fundida con el tema anterior.
            if let Some(row) = snap.rows.get(snap.active) {
                if let Some(art) = &row.player_title {
                    self.canvas.draw(art, tx, title_y, 1.0);
                }
                if let Some(art) = &row.player_artist {
                    self.canvas.draw(art, tx, artist_y, 1.0);
                }
            }
            let times = format!("{} / {}", clock(elapsed), clock(seg_len));
            let times_art = match self
                .rockola
                .as_ref()
                .and_then(|st| st.times_cache.get(&times).cloned())
            {
                Some(cached) => Some(cached),
                None => {
                    let size = (region.h * 0.21).clamp(18.0, 28.0);
                    let built = self
                        .editorial_text_art(&times, size, 600, "#E3EEF7", 320.0)
                        .map(Arc::new);
                    if let (Some(st), Some(art)) = (self.rockola.as_mut(), &built) {
                        st.times_cache.insert(times.clone(), art.clone());
                    }
                    built
                }
            };
            if let Some(art) = &times_art {
                let x = region.x + region.w - 36.0 - art.width() as f32;
                let y = region.y + (region.h - art.height() as f32) / 2.0;
                self.canvas.draw(art, x as i32, y as i32, 0.95);
            }
        }

        &self.canvas
    }

    /// Compone un fotograma de la plantilla editorial de rockola: portada con
    /// vinilo arriba a la izquierda, letra y datos del álbum en el centro,
    /// listado completo a la derecha (con desplazamiento vertical discreto si
    /// no cabe) y pasarela de portadas abajo a la izquierda. Todo sale del
    /// mismo segmento activo en `t_ms`.
    fn compose_rockola_editorial(&mut self, t_ms: i64) -> &Raster {
        const FOCUS_MS: i64 = 320;
        self.canvas.copy_from(&self.board);

        struct Snap {
            active: usize,
            prev_active: usize,
            blend: f32,
            old_album: usize,
            new_album: usize,
            albums: Vec<RockolaEditorialAlbum>,
            segments: Vec<RockolaEditorialSegment>,
            vinyl: Option<Arc<Raster>>,
            nav: Vec<Arc<Raster>>,
            right_link: Option<Arc<Raster>>,
            artist_header: Option<Arc<Raster>>,
            empty_lyrics: Option<Arc<Raster>>,
            carousel_slots: usize,
            carousel_tile: f32,
            carousel_gap: f32,
        }

        let snap = {
            let st = self.rockola.as_ref().expect("rockola adjunta");
            let ed = st.editorial.as_ref().expect("estado editorial");
            let active = rb_display_segment(&st.segments, t_ms);
            let seg = st.segments.get(active);
            let active_start = seg.map(|s| s.start_ms).unwrap_or(0);
            let mut prev_active = active;
            let mut blend = 1.0f32;
            if active_start > 0 && t_ms >= active_start && t_ms < active_start + FOCUS_MS {
                let prev = rb_display_segment(&st.segments, active_start - 1);
                if prev != active {
                    prev_active = prev;
                    let p = ((t_ms - active_start) as f32 / FOCUS_MS as f32).clamp(0.0, 1.0);
                    blend = p * p * (3.0 - 2.0 * p);
                }
            }
            let new_album = st.seg_album.get(active).copied().unwrap_or(0);
            let old_album = st.seg_album.get(prev_active).copied().unwrap_or(new_album);
            let artist_key = seg
                .and_then(|s| clean(&s.artist).or_else(|| clean(&s.title)))
                .unwrap_or("")
                .to_string();
            Snap {
                active,
                prev_active,
                blend,
                old_album,
                new_album,
                albums: ed.albums.clone(),
                segments: ed.segments.clone(),
                vinyl: ed.vinyl.clone(),
                nav: ed.nav.clone(),
                right_link: ed.right_link.clone(),
                artist_header: ed.artist_headers.get(&artist_key).cloned().flatten(),
                empty_lyrics: ed.empty_lyrics.clone(),
                carousel_slots: ed.carousel_slots.max(1),
                carousel_tile: ed.carousel_tile,
                carousel_gap: ed.carousel_gap,
            }
        };

        // Cabecera editorial: artista, navegación y enlace.
        if let Some(region) = self.ed_header_region {
            if let Some(art) = &snap.artist_header {
                let y = region.y + (region.h - art.height() as f32) * 0.5;
                self.canvas.draw(art, region.x as i32, y as i32, 1.0);
            }
            let mut nx = region.x + region.w * 0.25;
            for art in &snap.nav {
                let y = region.y + (region.h - art.height() as f32) * 0.5;
                self.canvas.draw(art, nx as i32, y as i32, 0.95);
                nx += art.width() as f32 + (region.w * 0.035).max(14.0);
            }
            if let Some(art) = &snap.right_link {
                let x = region.x + region.w - art.width() as f32;
                let y = region.y + (region.h - art.height() as f32) * 0.5;
                self.canvas.draw(art, x as i32, y as i32, 0.95);
            }
        }

        // Panel izquierdo: vinilo detrás y portada del álbum delante.
        if let Some(cover) = self.ed_cover_region {
            if let Some(vinyl) = &snap.vinyl {
                let d = vinyl.width() as f32;
                // El centro y la etiqueta del vinilo quedan ocultos tras la
                // portada; a la vista solo asoma el surco negro por la derecha.
                let cx = cover.x + cover.w * 0.84;
                let cy = cover.y + cover.h * 0.5;
                self.canvas.draw(
                    vinyl,
                    (cx - d * 0.5).round() as i32,
                    (cy - d * 0.5).round() as i32,
                    1.0,
                );
            }
            self.canvas
                .fill_rect(cover.x, cover.y, cover.w, cover.h, [230, 216, 209, 255]);
            let new_art = snap
                .albums
                .get(snap.new_album)
                .and_then(|a| a.large.as_ref());
            let old_art = snap
                .albums
                .get(snap.old_album)
                .and_then(|a| a.large.as_ref());
            if snap.old_album == snap.new_album {
                if let Some(art) = new_art {
                    self.canvas.draw(art, cover.x as i32, cover.y as i32, 1.0);
                }
            } else {
                match (old_art, new_art) {
                    (Some(old), Some(new)) => {
                        self.canvas.draw(old, cover.x as i32, cover.y as i32, 1.0);
                        self.canvas
                            .draw(new, cover.x as i32, cover.y as i32, snap.blend);
                    }
                    (Some(old), None) => {
                        self.canvas
                            .draw(old, cover.x as i32, cover.y as i32, 1.0 - snap.blend);
                    }
                    (None, Some(new)) => {
                        self.canvas
                            .draw(new, cover.x as i32, cover.y as i32, snap.blend);
                    }
                    (None, None) => {}
                }
            }
            // Borde muy sutil, como una lámina impresa.
            let border = [122, 96, 89, 42];
            self.canvas
                .fill_rect(cover.x, cover.y, cover.w, 1.0, border);
            self.canvas
                .fill_rect(cover.x, cover.y + cover.h - 1.0, cover.w, 1.0, border);
            self.canvas
                .fill_rect(cover.x, cover.y, 1.0, cover.h, border);
            self.canvas
                .fill_rect(cover.x + cover.w - 1.0, cover.y, 1.0, cover.h, border);
        }

        // Panel central: información del álbum, tema en curso y letra.
        if let Some(region) = self.ed_lyrics_region {
            let (title_size, meta_size, now_size, header_h) = ed_center_metrics(region);
            let album_art = snap.albums.get(snap.new_album);
            if let Some(title) = album_art.and_then(|a| a.title.as_ref()) {
                self.canvas
                    .draw(title, region.x as i32, region.y as i32, 1.0);
            }
            let meta_y = region.y + title_size * 1.15;
            if let Some(meta) = album_art.and_then(|a| a.meta.as_ref()) {
                self.canvas.draw(meta, region.x as i32, meta_y as i32, 1.0);
            }
            let now_y = meta_y + meta_size * 1.75;
            if let Some(now) = snap
                .segments
                .get(snap.active)
                .and_then(|s| s.now_playing.as_ref())
            {
                let r = (now_size * 0.34).clamp(5.0, 10.0);
                let cx = region.x + r + 0.5;
                let cy = now_y + now.height() as f32 * 0.5;
                draw_circle_outline(&mut self.canvas, cx, cy, r, 1.3, [62, 48, 45, 225]);
                let tri_h = r * 0.86;
                let tri_w = tri_h * 0.78;
                for row in 0..tri_h.max(1.0) as i32 {
                    let mid = tri_h * 0.5;
                    let wdt =
                        tri_w * (1.0 - (row as f32 - mid).abs() / mid.max(1.0)).clamp(0.0, 1.0);
                    self.canvas.fill_rect(
                        cx - tri_w * 0.28,
                        cy - tri_h * 0.5 + row as f32,
                        wdt.max(1.0),
                        1.0,
                        [62, 48, 45, 235],
                    );
                }
                self.canvas
                    .draw(now, (region.x + now_size * 1.45) as i32, now_y as i32, 1.0);
            }
            let lyrics_top = region.y + header_h;
            if let Some(lyrics) = snap
                .segments
                .get(snap.active)
                .and_then(|s| s.lyrics.as_ref())
            {
                self.canvas
                    .draw(lyrics, region.x as i32, lyrics_top as i32, 1.0);
            } else if let Some(empty) = &snap.empty_lyrics {
                self.canvas
                    .draw(empty, region.x as i32, (lyrics_top + 4.0) as i32, 0.9);
            }
        }

        // Panel derecho: listado completo con resaltado y desplazamiento
        // vertical suave cuando el tema activo queda fuera de la ventana.
        if let Some(region) = self.rb_index_region {
            let (row_h, _title_size, _num_size) = ed_index_metrics(region);
            let visible = ((region.h / row_h).floor() as usize).max(1);
            let start_for = |i: usize| i.saturating_sub(visible.saturating_sub(1)) as f32;
            let scroll_from = start_for(snap.prev_active);
            let scroll_to = start_for(snap.active);
            let scroll_y = (scroll_from + (scroll_to - scroll_from) * snap.blend) * row_h;
            let clip_top = region.y;
            let clip_bottom = region.y + region.h;
            for (i, seg_art) in snap.segments.iter().enumerate() {
                let y = region.y + i as f32 * row_h - scroll_y;
                if y + row_h <= clip_top || y >= clip_bottom {
                    continue;
                }
                let weight = if i == snap.active {
                    snap.blend
                } else if snap.prev_active != snap.active && i == snap.prev_active {
                    1.0 - snap.blend
                } else {
                    0.0
                };
                if weight > 0.001 {
                    let band_top = (y + 2.0).max(clip_top);
                    let band_bottom = (y + row_h - 4.0).min(clip_bottom);
                    if band_bottom > band_top {
                        fill_round_rect(
                            &mut self.canvas,
                            region.x - 10.0,
                            band_top,
                            region.w + 20.0,
                            band_bottom - band_top,
                            5.0,
                            [255, 251, 248, (205.0 * weight).round() as u8],
                        );
                        let accent_top = (y + 9.0).max(clip_top);
                        let accent_bottom = (y + row_h - 9.0).min(clip_bottom);
                        if accent_bottom > accent_top {
                            fill_round_rect(
                                &mut self.canvas,
                                region.x - 10.0,
                                accent_top,
                                3.0,
                                accent_bottom - accent_top,
                                1.5,
                                [142, 91, 86, (205.0 * weight).round() as u8],
                            );
                        }
                    }
                }
                if let Some(row) = &seg_art.row_off {
                    draw_clipped_vertical(
                        &mut self.canvas,
                        row,
                        region.x as i32,
                        y.round() as i32,
                        1.0,
                        clip_top,
                        clip_bottom,
                    );
                }
                if weight > 0.001 {
                    if let Some(row) = &seg_art.row_on {
                        draw_clipped_vertical(
                            &mut self.canvas,
                            row,
                            region.x as i32,
                            y.round() as i32,
                            weight,
                            clip_top,
                            clip_bottom,
                        );
                    }
                }
            }
        }

        // Pasarela inferior: solo ocupa la anchura de los dos paneles de la
        // izquierda. Si hay más álbumes que huecos, se desplaza en horizontal.
        if let Some(region) = self.ed_carousel_region {
            let count = snap.albums.len();
            let tile = snap.carousel_tile;
            let gap = snap.carousel_gap;
            let slots = snap.carousel_slots;
            let start_for = |album: usize| -> f32 {
                if count <= slots {
                    0.0
                } else {
                    album.saturating_sub(slots.saturating_sub(1)) as f32
                }
            };
            let from = start_for(snap.old_album);
            let to = start_for(snap.new_album);
            let shift = (from + (to - from) * snap.blend) * (tile + gap);
            let base_x = if count <= slots {
                let total = count as f32 * tile + count.saturating_sub(1) as f32 * gap;
                region.x + (region.w - total) * 0.5
            } else {
                region.x
            };
            let y = region.y + ((region.h - tile) * 0.5).max(0.0);
            let clip = (region.x, region.y, region.x + region.w, region.y + region.h);
            let factor = |ai: usize| -> f32 {
                if snap.old_album == snap.new_album {
                    return if snap.new_album == ai { 1.0 } else { 0.0 };
                }
                let mut k = 0.0;
                if snap.old_album == ai {
                    k += 1.0 - snap.blend;
                }
                if snap.new_album == ai {
                    k += snap.blend;
                }
                k.clamp(0.0, 1.0)
            };
            for (ai, album) in snap.albums.iter().enumerate() {
                let x = base_x + ai as f32 * (tile + gap) - shift;
                if x + tile <= clip.0 || x >= clip.2 {
                    continue;
                }
                let k = factor(ai);
                if let Some(gray) = &album.carousel_gray {
                    draw_clipped_rect(&mut self.canvas, gray, x, y, 1.0, clip);
                } else {
                    let left = x.max(clip.0);
                    let right = (x + tile).min(clip.2);
                    if right > left {
                        self.canvas
                            .fill_rect(left, y, right - left, tile, [216, 200, 194, 255]);
                    }
                }
                if k > 0.001 {
                    if let Some(color) = &album.carousel {
                        draw_clipped_rect(&mut self.canvas, color, x, y, k, clip);
                    }
                    let alpha = (225.0 * k).round().clamp(0.0, 255.0) as u8;
                    let border = [62, 46, 44, alpha];
                    let left = x.max(clip.0);
                    let right = (x + tile).min(clip.2);
                    if right > left {
                        self.canvas.fill_rect(left, y, right - left, 2.0, border);
                        self.canvas
                            .fill_rect(left, y + tile - 2.0, right - left, 2.0, border);
                    }
                    if x >= clip.0 && x < clip.2 {
                        self.canvas.fill_rect(x, y, 2.0, tile, border);
                    }
                    let rx = x + tile - 2.0;
                    if rx >= clip.0 && rx < clip.2 {
                        self.canvas.fill_rect(rx, y, 2.0, tile, border);
                    }
                }
            }
        }

        &self.canvas
    }

    /// Fija el estilo, la paleta y el subrayado de la letra.
    pub fn with_look(mut self, look: Look) -> Self {
        self.look = look;
        self
    }

    /// Elige entre barrido progresivo y resaltado completo.
    pub fn with_wipe(mut self, wipe: bool) -> Self {
        self.highlight = if wipe {
            HighlightMode::Wipe
        } else {
            HighlightMode::Full
        };
        self
    }

    /// Elige la modalidad de resaltado: barrido, completo o palabra por palabra.
    pub fn with_highlight(mut self, highlight: HighlightMode) -> Self {
        self.highlight = highlight;
        self
    }

    /// Elige colores, intensidad y dirección del degradado de fondo.
    pub fn with_gradient(mut self, gradient: GradientStyle) -> Self {
        self.gradient = gradient;
        self
    }

    /// Desplaza en bloque las regiones de la ficha, el título y la pista.
    /// La línea de tiempo queda fija como referencia. Debe llamarse antes de
    /// `with_media`, que rasteriza esas regiones.
    pub fn with_meta_offset(mut self, x: f32, y: f32) -> Self {
        self.meta_offset_x = x.clamp(-0.5, 0.5);
        self.meta_offset_y = y.clamp(-0.5, 0.5);
        let dx = self.meta_offset_x * self.spec.width as f32;
        let dy = self.meta_offset_y * self.spec.height as f32;
        let frame_w = self.spec.width as f32;
        let frame_h = self.spec.height as f32;
        let shift = |region: &mut Pixels| {
            region.x = (region.x + dx).clamp(0.0, (frame_w - region.w).max(0.0));
            region.y = (region.y + dy).clamp(0.0, (frame_h - region.h).max(0.0));
        };
        if let Some(region) = self.ficha_region.as_mut() {
            shift(region);
        }
        if let Some(region) = self.title_region.as_mut() {
            shift(region);
        }
        if let Some(region) = self.track_region.as_mut() {
            shift(region);
        }
        self
    }

    /// Ajustes de posición y color por campo de metadato.
    pub fn with_meta_overrides(mut self, overrides: MetaOverrides) -> Self {
        self.meta_overrides = overrides;
        self
    }

    /// Color manual de un campo, si el usuario lo definió.
    fn meta_color_override(&self, field: MetaField) -> Option<String> {
        self.meta_overrides
            .get(&field)
            .and_then(|value| value.color.as_deref())
            .and_then(normalize_hex)
    }

    /// Color efectivo de un campo: manual o el propio de la plantilla.
    fn meta_color(&self, field: MetaField, default: &str) -> String {
        self.meta_color_override(field)
            .unwrap_or_else(|| default.to_string())
    }

    /// Convierte una fila de ficha en un `<text>` con un `<tspan>` por campo.
    /// Así Sello y Año comparten línea pero cada uno conserva su color.
    fn meta_row_svg(&self, row: &FichaRow, x: f32, y: f32, style: &MetaTextStyle<'_>) -> String {
        let separator_color = row
            .segments
            .first()
            .map(|segment| segment.color)
            .unwrap_or("#7E7A72");
        let mut spans = String::new();
        for (index, segment) in row.segments.iter().enumerate() {
            if index > 0 {
                spans.push_str(&format!("<tspan fill=\"{separator_color}\"> · </tspan>"));
            }
            spans.push_str(&format!(
                "<tspan fill=\"{}\">{}</tspan>",
                self.meta_color(segment.field, segment.color),
                escape_xml(&segment.text)
            ));
        }
        format!(
            "<text x=\"{x}\" y=\"{y}\" text-anchor=\"{}\" font-family=\"{}\" \
             font-weight=\"{}\" font-size=\"{}\" letter-spacing=\"{}\">{spans}</text>\n",
            style.anchor, style.font, style.weight, style.size, style.spacing
        )
    }

    /// Tamaño del grupo de metadatos, acotado a lo que la interfaz permite.
    fn group_scale(&self) -> f32 {
        self.editorial.meta_group_scale.clamp(0.8, 2.0)
    }

    /// Aplica el tamaño de grupo a la región de la ficha o del título.
    ///
    /// Conserva el ancla de alineación del grupo: un grupo alineado a la
    /// izquierda crece hacia la derecha sin mover su borde izquierdo, uno a la
    /// derecha crece hacia la izquierda y uno centrado crece alrededor de su
    /// centro. El ancho se acota al espacio libre desde esa ancla, así el
    /// grupo nunca se corre de lado para caber en el cuadro.
    fn scaled_meta_region(&self, region: Pixels) -> Pixels {
        let scale = self.group_scale();
        if (scale - 1.0).abs() < f32::EPSILON {
            return region;
        }
        let frame_w = self.spec.width as f32;
        let frame_h = self.spec.height as f32;
        let margin_x = frame_w * 0.02;
        let margin_y = frame_h * 0.01;
        let max_w = (frame_w - margin_x * 2.0).max(1.0);
        let max_h = (frame_h - margin_y * 2.0).max(1.0);
        let mut w = (region.w * scale).min(max_w).max(1.0);
        let h = (region.h * scale).min(max_h).max(1.0);
        let x = match self.ficha_align {
            TextAlign::Left => {
                w = w.min((frame_w - margin_x - region.x).max(1.0));
                region.x
            }
            TextAlign::Right => {
                let right = region.x + region.w;
                w = w.min((right - margin_x).max(1.0));
                right - w
            }
            TextAlign::Center => {
                let center = region.x + region.w / 2.0;
                let half_room = (center - margin_x)
                    .min(frame_w - margin_x - center)
                    .max(0.5);
                w = w.min(half_room * 2.0);
                center - w / 2.0
            }
        }
        .clamp(margin_x, (frame_w - margin_x - w).max(margin_x));
        // En vertical conserva el borde hacia afuera del cuadro: una ficha
        // inferior gana altura hacia arriba y una superior hacia abajo, sin
        // invadir la barra o la cabecera.
        let y = if region.y + region.h / 2.0 > frame_h / 2.0 {
            region.y + region.h - h
        } else {
            region.y
        }
        .clamp(margin_y, (frame_h - margin_y - h).max(margin_y));
        Pixels { x, y, w, h }
    }

    /// Aplica el desplazamiento del grupo a un rectángulo ya calculado.
    fn meta_rect(&self, rect: Pixels) -> Pixels {
        let frame_w = self.spec.width as f32;
        let frame_h = self.spec.height as f32;
        Pixels {
            x: (rect.x + self.meta_offset_x * frame_w).clamp(0.0, (frame_w - rect.w).max(0.0)),
            y: (rect.y + self.meta_offset_y * frame_h).clamp(0.0, (frame_h - rect.h).max(0.0)),
            ..rect
        }
    }

    /// Elige los tres colores y las opciones de la familia Editorial.
    pub fn with_editorial(mut self, editorial: EditorialStyle) -> Self {
        let dy = editorial.lyric_offset.clamp(-0.4, 0.4) * self.spec.height as f32;
        self.lyric.y =
            (self.lyric.y + dy).clamp(0.0, (self.spec.height as f32 - self.lyric.h).max(0.0));
        if self.glossy && self.layout != TemplateLayout::SplitPlayer {
            // La lista no puede invadir la cabecera: el desplazamiento de la
            // letra se acota al espacio que queda debajo.
            if let Some(header) = self.ficha_region {
                let min = header.y + header.h + self.spec.height as f32 * 0.01;
                self.lyric.y = self.lyric.y.max(min);
            }
        }
        self.editorial = editorial;
        if !self.editorial.show_logo {
            self.wordmark = None;
            self.outro_wordmark = None;
        } else if !self.manual_wordmark {
            if let (Some(base), Some(region)) =
                (self.wordmark_base.as_deref(), self.wordmark_region)
            {
                self.wordmark = self.build_editorial_logo(base, region);
            }
        }
        self
    }

    /// Carga el logotipo propio del canal. Sustituye al wordmark de la piel en
    /// las familias que lo tienen y al logo superior de Editorial.
    pub fn with_editorial_logo(mut self, bytes: Option<&[u8]>) -> Self {
        self.editorial_logo_base = bytes
            .and_then(|data| Raster::from_image_bytes(data).ok())
            .map(Arc::new);
        if self.editorial.show_logo {
            if let Some(base) = self.editorial_logo_base.as_deref() {
                // El arrastre reconstruye desde la base: si hay logo propio,
                // debe previsualizar ese logo y no el wordmark de la piel.
                self.wordmark_base = self.editorial_logo_base.clone();
                self.outro_wordmark = self.build_outro_wordmark(base);
                if let Some(region) = self.logo_region {
                    self.editorial_logo = self
                        .build_editorial_logo(base, region)
                        .map(|(art, rect)| (Arc::new(art), rect));
                } else if let Some(region) = self.wordmark_region {
                    self.wordmark = self.build_editorial_logo(base, region);
                }
            }
        }
        self
    }

    /// Ajusta tamaño, peso, color, alineación y aire de la letra.
    pub fn with_lyric_layout(mut self, layout: LyricLayout) -> Self {
        self.lyric_layout = layout;
        self
    }

    /// Ajusta el encuadre de la portada dentro de su región.
    pub fn with_artwork_framing(mut self, x: f32, y: f32, zoom: f32) -> Self {
        self.artwork_focus_x = x.clamp(0.0, 1.0);
        self.artwork_focus_y = y.clamp(0.0, 1.0);
        self.artwork_zoom = zoom.clamp(1.0, 3.0);
        self
    }

    /// Elige si la portada cubre o contiene su región.
    pub fn with_artwork_fit(mut self, fit: ArtworkFit) -> Self {
        self.artwork_fit = fit;
        self
    }

    /// Mueve el logo en memoria para la previsualización del arrastre.
    ///
    /// No toca el manifiesto ni el sidecar: el ajuste se guarda al soltar.
    pub fn move_wordmark(&mut self, center_x: f32, center_y: f32) -> bool {
        let center = (center_x.clamp(0.0, 1.0), center_y.clamp(0.0, 1.0));
        // Editorial V usa la región `logo`; Chicha y Gradiente, `wordmark`.
        if let (Some(base), Some(region)) = (
            self.editorial_logo_base
                .as_deref()
                .or(self.end_logo_base.as_deref()),
            self.logo_region,
        ) {
            return match self.build_logo_at(base, region, Some(center)) {
                Some((art, rect)) => {
                    self.editorial_logo = Some((Arc::new(art), rect));
                    true
                }
                None => false,
            };
        }
        let (Some(base), Some(region)) = (self.wordmark_base.as_deref(), self.wordmark_region)
        else {
            return false;
        };
        match self.build_logo_at(base, region, Some(center)) {
            Some(moved) => {
                self.wordmark = Some(moved);
                true
            }
            None => false,
        }
    }

    /// Rectángulo real del logo visible en coordenadas 0-1.
    pub fn wordmark_box(&self) -> Option<(f32, f32, f32, f32)> {
        let rect = self
            .wordmark
            .as_ref()
            .map(|(_, rect)| rect)
            .or_else(|| self.editorial_logo.as_ref().map(|(_, rect)| rect))?;
        let frame_w = self.spec.width as f32;
        let frame_h = self.spec.height as f32;
        Some((
            rect.x / frame_w,
            rect.y / frame_h,
            rect.w / frame_w,
            rect.h / frame_h,
        ))
    }

    /// Registra una degradación para que el export la reporte en vez de
    /// tragársela. Se ignora si ya se avisó lo mismo o si hay demasiadas.
    fn warn(&self, msg: &str) {
        let mut list = self.warnings.borrow_mut();
        if list.len() < 8 && !list.iter().any(|w| w == msg) {
            list.push(msg.to_string());
        }
    }

    /// Vacía y devuelve las degradaciones acumuladas al componer.
    pub fn take_warnings(&self) -> Vec<String> {
        std::mem::take(&mut *self.warnings.borrow_mut())
    }

    /// Ajusta el nivel de ficha y el movimiento de la portada.
    ///
    /// Debe llamarse **antes** de [`Renderer::with_media`], que es quien
    /// rasteriza la ficha.
    pub fn with_options(mut self, ficha: FichaLevel, breathe: bool) -> Self {
        self.ficha_level = ficha;
        self.breathe = breathe;
        self
    }

    /// Indica si la composición clásica debe dibujar el marco glossy.
    fn draws_glossy_frame(&self) -> bool {
        self.glossy && self.layout != TemplateLayout::SplitPlayer
    }

    /// Acota la letra entre el header y el techo del reproductor.
    fn clamp_split_lyric(&mut self) {
        let h = self.spec.height as f32;
        // El techo no se mide por el borde de la región sino por la línea más
        // alta que realmente se dibuja: la anterior en 3 líneas, la activa en
        // 1–2. Así el usuario puede subir el bloque sin invadir la cabecera.
        let top_fraction = if self.lyric_layout.lines >= 3 {
            0.12
        } else {
            0.34
        };
        let min = self
            .ficha_region
            .map(|region| region.y + region.h + h * 0.01 - self.lyric.h * top_fraction)
            .unwrap_or(0.0)
            .max(0.0);
        let max = (self.progress.y - h * 0.01 - self.lyric.h).max(min);
        self.lyric.y = self.lyric.y.clamp(min, max);
    }

    /// Adjunta los picos de la onda, en 0..1.
    pub fn with_waveform(mut self, peaks: Vec<f32>) -> Self {
        self.waveform = peaks;
        self
    }

    /// Fija la tipografía usada para las líneas de letra.
    pub fn with_lyric_font(mut self, font: crate::LyricFont) -> Self {
        self.lyric_font = font;
        self
    }

    /// Fija las familias de los roles de la familia cinematográfica.
    pub fn with_cinematic_fonts(
        mut self,
        title: crate::LyricFont,
        meta: crate::LyricFont,
        ui: crate::LyricFont,
    ) -> Self {
        self.title_font = Some(title);
        self.meta_font = Some(meta);
        self.ui_font = Some(ui);
        self
    }

    /// Altura reservada a la onda dentro de la barra.
    fn build_artwork_from(&self, image: Option<&Raster>, region: Pixels) -> Option<Raster> {
        let image = image?;
        let mut layer = Raster::new(region.w as u32, region.h as u32);

        // Encuadre tipo "cover": escala al mayor de los dos ejes y recorta.
        // El zoom y el punto focal permiten elegir qué parte de la imagen se ve
        // cuando la proporción original no coincide con la región. En
        // horizontal solo se aplican si la plantilla lo permite.
        let vertical = self.spec.height > self.spec.width;
        // Retrato no admite zoom ni punto focal: la portada llena el panel
        // con el encuadre cover base.
        let apply_framing =
            self.layout != TemplateLayout::SplitPlayer && (vertical || self.framing);
        // El ajuste cover/contain es exclusivo de Retrato. En las plantillas
        // clásicas se ignora aunque el proyecto guarde el valor.
        let fit = if self.layout == TemplateLayout::SplitPlayer {
            self.artwork_fit
        } else {
            ArtworkFit::Cover
        };
        let (scale, center_x, center_y) = match fit {
            ArtworkFit::Contain => (
                artwork_scale(
                    image.width() as f32,
                    image.height() as f32,
                    region.w,
                    region.h,
                    ArtworkFit::Contain,
                ),
                region.w / 2.0,
                region.h / 2.0,
            ),
            ArtworkFit::Cover => {
                let focus_x = if apply_framing {
                    self.artwork_focus_x
                } else {
                    0.5
                };
                let focus_y = if apply_framing {
                    self.artwork_focus_y
                } else {
                    0.5
                };
                let zoom = if apply_framing {
                    self.artwork_zoom
                } else {
                    1.0
                };
                let scale = artwork_scale(
                    image.width() as f32,
                    image.height() as f32,
                    region.w,
                    region.h,
                    ArtworkFit::Cover,
                ) * zoom;
                let drawn_w = image.width() as f32 * scale;
                let drawn_h = image.height() as f32 * scale;
                (
                    scale,
                    region.w / 2.0 + (0.5 - focus_x) * drawn_w,
                    region.h / 2.0 + (0.5 - focus_y) * drawn_h,
                )
            }
        };
        layer.draw_centered(image, center_x, center_y, scale, 1.0);
        if self.artwork_style == ArtworkStyle::Cinematic {
            self.apply_cinematic_mask(&mut layer, region);
        }
        Some(layer)
    }

    /// Funde los bordes de la foto con el fondo para que no parezca un rectángulo.
    fn apply_cinematic_mask(&self, layer: &mut Raster, region: Pixels) {
        let width = layer.width() as f32;
        let height = layer.height() as f32;
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let smooth = |t: f32| {
            let t = t.clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let photo_right = region.x > self.spec.width as f32 * 0.25;
        let photo_left = region.x + region.w < self.spec.width as f32 * 0.75;
        let side_fade = (width * 0.30).max(1.0);
        let bottom_fade = (height * 0.16).max(1.0);
        let edge_fade = (width * 0.06).max(1.0);

        for y in 0..layer.height() {
            for x in 0..layer.width() {
                let mut alpha = 1.0f32;
                if photo_right {
                    alpha *= smooth(x as f32 / side_fade);
                    alpha *= smooth((height - 1.0 - y as f32) / bottom_fade);
                } else if photo_left {
                    alpha *= smooth((width - 1.0 - x as f32) / side_fade);
                    alpha *= smooth((height - 1.0 - y as f32) / bottom_fade);
                } else {
                    // Foto superior a todo el ancho: funde el pie y los lados.
                    alpha *= smooth((height - 1.0 - y as f32) / (height * 0.30).max(1.0));
                    alpha *= smooth(x as f32 / edge_fade);
                    alpha *= smooth((width - 1.0 - x as f32) / edge_fade);
                }
                if alpha >= 0.999 {
                    continue;
                }
                let index = (y as usize * layer.width() as usize + x as usize) * 4;
                let data = layer.pixmap.data_mut();
                data[index] = (data[index] as f32 * alpha) as u8;
                data[index + 1] = (data[index + 1] as f32 * alpha) as u8;
                data[index + 2] = (data[index + 2] as f32 * alpha) as u8;
                data[index + 3] = (data[index + 3] as f32 * alpha) as u8;
            }
        }
    }

    /// Rasteriza el título y el artista del formato vertical.
    fn build_title(&self, meta: &Meta, region: Pixels) -> Option<Raster> {
        let title = clean(&meta.title)?.to_uppercase();
        let artist = clean(&meta.artist).unwrap_or_default();
        let base = (region.h * 0.62).clamp(10.0, 190.0);
        let mut size = base * self.editorial.title_scale.clamp(0.6, 1.6);
        let mut small = base * 0.38 * self.editorial.artist_scale.clamp(0.6, 1.6);
        let needed = size * 1.05 + small * 1.2;
        if needed > region.h {
            let fit = region.h / needed;
            size *= fit;
            small *= fit;
        }
        let width = 4000.0;
        let height = size * 1.05 + small * 1.2 + size * 0.35;
        let title_fill = self
            .meta_color_override(MetaField::Title)
            .unwrap_or_else(|| "url(#t)".to_string());
        let artist_fill = self.meta_color(MetaField::Artist, "#C9C3B4");

        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}">
  <defs>
    <linearGradient id="t" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0%" stop-color="{a}"/>
      <stop offset="45%" stop-color="{b}"/>
      <stop offset="100%" stop-color="{c}"/>
    </linearGradient>
  </defs>
  <text x="{cx}" y="{y1}" text-anchor="middle" font-family="Bungee" font-size="{size}"
        fill="{title_fill}" stroke="#08211F" stroke-width="{stroke}" stroke-linejoin="round"
        paint-order="stroke">{title}</text>
  <text x="{cx}" y="{y2}" text-anchor="middle" font-family="Sniglet" font-weight="800"
        font-size="{small}" fill="{artist_fill}">{artist}</text>
</svg>"##,
            cx = width / 2.0,
            a = self.look.palette.a,
            b = self.look.palette.b,
            c = self.look.palette.c,
            y1 = size * 1.05,
            y2 = size * 1.05 + small * 1.2,
            size = size,
            small = small,
            stroke = size * 0.09,
            title = escape_xml(&title),
            artist = escape_xml(artist),
            width = width,
            height = height,
        );

        let first = rasterize(&self.fonts, &svg).ok()?;
        let (bx, by, bw, _) = first.ink_bbox()?;
        let scale = (region.w / bw as f32).min(1.0);
        let full = if (scale - 1.0).abs() > f32::EPSILON {
            rasterize_scaled(&self.fonts, &svg, scale).ok()?
        } else {
            first
        };
        let mut out = Raster::new(
            region.w.round().max(1.0) as u32,
            region.h.round().max(1.0) as u32,
        );
        let x = (region.w - bw as f32 * scale) / 2.0 - bx as f32 * scale;
        let y = -(by as f32) * scale;
        out.draw(&full, x.round() as i32, y.round() as i32, 1.0);
        Some(out)
    }

    /// Rasteriza un SVG y lo ajusta a la caja disponible.
    fn fit_art_with(&self, svg: &str, max_w: f32, max_h: Option<f32>) -> Option<Raster> {
        let first = rasterize(&self.fonts, svg).ok()?;
        let (_, _, w, h) = first.ink_bbox()?;

        let mut scale = if w as f32 > max_w {
            max_w / w as f32
        } else {
            1.0
        };
        if let Some(max_h) = max_h {
            if h as f32 > max_h {
                scale = scale.min(max_h / h as f32);
            }
        }

        let full = if (scale - 1.0).abs() > f32::EPSILON {
            rasterize_scaled(&self.fonts, svg, scale).ok()?
        } else {
            first
        };

        let (bx, by, bw, bh) = full.ink_bbox()?;
        full.crop(bx as i32, by as i32, bw, bh)
    }

    /// Rasteriza la ficha documental, omitiendo lo que no existe.
    fn build_ficha(&self, meta: &Meta, region: Pixels) -> Option<Raster> {
        if self.ficha_style == FichaStyle::Cinematic {
            return self.build_cinematic_ficha(meta, region);
        }
        if self.ficha_style == FichaStyle::Editorial {
            return self.build_editorial_ficha(meta, region);
        }
        let rows = ficha_rows(meta, self.ficha_level);
        if rows.is_empty() {
            return None;
        }

        // El tope crece con el grupo: si no, el tamaño pedido se recorta acá.
        let base =
            (region.h / (rows.len() as f32 * 1.55 + 0.3)).clamp(8.0, 34.0 * self.group_scale());
        let mut sizes: Vec<f32> = rows
            .iter()
            .map(|row| base * row.kind.scale(&self.editorial))
            .collect();
        let total: f32 = sizes.iter().map(|size| size * 1.55).sum::<f32>() + base * 0.3;
        if total > region.h {
            let fit = region.h / total;
            for size in &mut sizes {
                *size *= fit;
            }
        }
        let (x, anchor) = match self.ficha_align {
            TextAlign::Left => (0.0, "start"),
            TextAlign::Center => (region.w / 2.0, "middle"),
            TextAlign::Right => (region.w, "end"),
        };
        let mut body = String::new();
        let mut cursor = 0.0;
        for (row, size) in rows.iter().zip(sizes.iter()) {
            let y = cursor + size * 1.15;
            body.push_str(&self.meta_row_svg(
                row,
                x,
                y,
                &MetaTextStyle {
                    anchor,
                    font: "Sniglet",
                    weight: 800,
                    size: *size,
                    spacing: 0.5,
                },
            ));
            cursor += size * 1.55;
        }

        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\">\n{body}</svg>",
            region.w as u32, region.h as u32
        );
        rasterize(&self.fonts, &svg).ok()
    }

    /// Ficha compacta de las plantillas cinematográficas.
    fn build_cinematic_ficha(&self, meta: &Meta, region: Pixels) -> Option<Raster> {
        // La jerarquía no es un solo selector: el nombre y el título usan la
        // familia display; álbum y sello/año, la de metadatos.
        let title_font = self.title_font.as_ref().unwrap_or(&self.lyric_font);
        let meta_font = self.meta_font.as_ref().unwrap_or(&self.lyric_font);
        let mut rows: Vec<(FichaRow, &crate::LyricFont, u16)> = Vec::new();
        if let Some(artist) = clean(&meta.artist) {
            rows.push((
                FichaRow {
                    segments: vec![FichaSegment {
                        text: artist.to_uppercase(),
                        color: "#E9E4F5",
                        field: MetaField::Artist,
                    }],
                    kind: FichaRowKind::Artist,
                },
                title_font,
                700,
            ));
        }
        if let Some(title) = clean(&meta.title) {
            rows.push((
                FichaRow {
                    segments: vec![FichaSegment {
                        text: title.to_uppercase(),
                        color: "#FFFFFF",
                        field: MetaField::Title,
                    }],
                    kind: FichaRowKind::Title,
                },
                title_font,
                700,
            ));
        }
        if self.ficha_level == FichaLevel::Full {
            if let Some(album) = clean(&meta.album) {
                rows.push((
                    FichaRow {
                        segments: vec![FichaSegment {
                            text: album.to_uppercase(),
                            color: "#BDB6CC",
                            field: MetaField::Album,
                        }],
                        kind: FichaRowKind::Album,
                    },
                    meta_font,
                    600,
                ));
            }
            let mut bottom = Vec::new();
            if let Some(label) = clean(&meta.label) {
                bottom.push(FichaSegment {
                    text: label.to_string(),
                    color: "#8B849C",
                    field: MetaField::Label,
                });
            }
            if let Some(year) = meta.year {
                bottom.push(FichaSegment {
                    text: year.to_string(),
                    color: "#8B849C",
                    field: MetaField::Year,
                });
            }
            if !bottom.is_empty() {
                rows.push((
                    FichaRow {
                        segments: bottom,
                        kind: FichaRowKind::Details,
                    },
                    meta_font,
                    500,
                ));
            }
        }
        if rows.is_empty() {
            return None;
        }

        let base =
            (region.h / (rows.len() as f32 * 1.5 + 0.35)).clamp(10.0, 28.0 * self.group_scale());
        let mut sizes: Vec<f32> = rows
            .iter()
            .map(|(row, _, _)| base * row.kind.scale(&self.editorial))
            .collect();
        let total: f32 = sizes.iter().map(|size| size * 1.5).sum::<f32>() + base * 0.35;
        if total > region.h {
            let fit = region.h / total;
            for size in &mut sizes {
                *size *= fit;
            }
        }
        let mut body = String::new();
        let mut cursor = 0.0;
        for ((row, font, weight), size) in rows.iter().zip(sizes.iter()) {
            let y = cursor + size * 1.15;
            let family = font_family(&font.family);
            body.push_str(&self.meta_row_svg(
                row,
                0.0,
                y,
                &MetaTextStyle {
                    anchor: "start",
                    font: &family,
                    weight: *weight,
                    size: *size,
                    spacing: 1.6,
                },
            ));
            cursor += size * 1.5;
        }
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\">\n{body}</svg>",
            region.w as u32, region.h as u32
        );
        rasterize(&self.fonts, &svg).ok()
    }

    /// Compone el fotograma del instante `t_ms` y lo deja en el lienzo.
    pub fn compose(&mut self, t_ms: i64) -> &Raster {
        if self.rockola.is_some() {
            match self.layout {
                TemplateLayout::RockolaRb => return self.compose_rockola(t_ms),
                TemplateLayout::RockolaPerfil => return self.compose_rockola_perfil(t_ms),
                TemplateLayout::RockolaEditorial => return self.compose_rockola_editorial(t_ms),
                _ => {}
            }
        }
        self.canvas.copy_from(&self.board);
        self.draw_media(t_ms);

        let display =
            display_at_with_median(&self.doc, self.duration_ms, t_ms, self.median_interval_ms);
        let outro = matches!(&display, Display::Tail { outro: true, .. });

        if self.layout == TemplateLayout::SplitPlayer {
            self.draw_split_header();
            self.draw_lyrics(display.clone(), t_ms);
            self.draw_split_player(t_ms);
        } else if self.glossy {
            self.draw_glossy_header();
            self.draw_lyrics(display.clone(), t_ms);
            self.draw_glossy_player(t_ms);
        } else {
            self.draw_lyrics(display, t_ms);
        }

        if !outro && !self.glossy && self.progress_style == ProgressStyle::Editorial {
            self.draw_editorial_track();
        }
        if !self.glossy {
            self.draw_progress(t_ms);
        }
        if !outro {
            if self.show_sticker {
                self.draw_sticker();
            }
            self.draw_corner_wordmark();
        }
        if self.end_screen.enabled && t_ms >= self.end_screen_start_ms {
            let p = match self.end_screen.transition {
                EndTransition::Cut => 1.0,
                EndTransition::Fade => {
                    ((t_ms - self.end_screen_start_ms) as f32 / 400.0).clamp(0.0, 1.0)
                }
            };
            if let Some(art) = self.end_screen_art.as_deref() {
                self.canvas.draw(art, 0, 0, p);
            }
        }
        &self.canvas
    }

    /// Dibuja la letra flotante según la máquina de estados y las líneas visibles.
    fn draw_lyrics(&mut self, display: Display, t_ms: i64) {
        match display {
            Display::Idle => {}
            Display::Active(cue) => {
                let prev = self.previous_of(&cue);
                if self.lyric_layout.lines >= 3 {
                    self.draw_prev(prev);
                }
                let since = cue.start_ms.map(|s| t_ms - s).unwrap_or(ENTRY_MS);
                let progress = active_line_progress_with_median(
                    &self.doc,
                    &cue,
                    t_ms,
                    self.median_interval_ms,
                );
                let bottom = self.draw_active(&cue.text, since, progress);
                if self.lyric_layout.lines >= 2 {
                    if let Some(next) = self.doc.next_after_active(t_ms) {
                        let next = next.clone();
                        let gap = (self.lyric.h * 0.03 * self.lyric_layout.gap).max(10.0) as i32;
                        self.draw_next(&next.text, bottom + gap);
                    }
                }
            }
            Display::Instrumental { since_ms, until_ms } => {
                self.draw_instrumental(t_ms, since_ms, until_ms);
            }
            Display::Gap {
                since_ms,
                until_ms,
                show_rail,
            } => {
                if show_rail {
                    self.draw_instrumental(t_ms, since_ms, Some(until_ms));
                } else {
                    let prev = self.doc.active_at(t_ms).cloned();
                    // Solo la opción de tres bloques conserva la anterior. Con
                    // «activa y siguiente» el hueco muestra la próxima, nunca la
                    // que ya se cantó.
                    if self.lyric_layout.lines >= 3 {
                        self.draw_prev(prev);
                    }
                    if self.lyric_layout.lines >= 2 {
                        if let Some(next) = self.doc.next_after(t_ms.saturating_sub(1)) {
                            let next = next.clone();
                            self.draw_next(&next.text, 0);
                        }
                    }
                }
            }
            Display::Tail { since_ms, outro } => {
                if outro {
                    let prev = self.doc.active_at(t_ms).cloned();
                    let p = ((t_ms - (self.duration_ms - OUTRO_MS)) as f32 / 400.0).clamp(0.0, 1.0);
                    if self.lyric_layout.lines >= 3 {
                        self.draw_prev_faded(prev, 1.0 - p);
                    }
                    self.draw_outro(t_ms);
                } else {
                    self.draw_instrumental(t_ms, since_ms, None);
                }
            }
        }
    }

    /// Dibuja el raíl de tiempo de un pasaje instrumental.
    fn draw_instrumental(&mut self, t_ms: i64, since_ms: i64, until_ms: Option<i64>) {
        let style = self.instrumental_style;
        let colors = self.instrumental_colors(style);
        let (text, font, size, color) = self.instrumental_label(style);
        let key = format!(
            "rail|{style:?}|{text}|{size:.1}|{color}|{}|{}",
            font.family, font.weight
        );
        if !self.cache.contains_key(&key) {
            if let Some(art) = instrumental::render_label(&self.fonts, &font, size, &color, &text) {
                self.cache_put(
                    key.clone(),
                    CachedArt {
                        raster: Arc::new(art),
                        wipe: None,
                        words: None,
                    },
                );
            }
        }
        let label = self.cache.get(&key).map(|entry| entry.raster.clone());
        let ornament = if matches!(
            style,
            InstrumentalStyle::Chicha | InstrumentalStyle::Cinematic
        ) {
            self.note.clone()
        } else {
            None
        };
        let total = until_ms.map(|until| until - since_ms);
        let spec = instrumental::EqualizerSpec {
            style,
            region: self.lyric,
            elapsed_ms: (t_ms - since_ms).max(0),
            total_ms: total.filter(|total| *total > 0),
            bpm: self.bpm,
            label: label.as_deref(),
            ornament: ornament.as_deref(),
        };
        instrumental::draw_equalizer(&mut self.canvas, &spec, &colors);
    }

    fn instrumental_colors(&self, style: InstrumentalStyle) -> instrumental::EqualizerColors {
        let color = |hex: &str, alpha: u8| {
            let [r, g, b] = parse_hex_color(hex).unwrap_or([244, 239, 226]);
            [r, g, b, alpha]
        };
        // Si la letra tiene color manual, el ecualizador lo acompaña para no
        // romper la armonía del video. Sin color manual se conserva el acento
        // propio de cada familia.
        let manual = self.lyric_layout.color.as_deref().and_then(normalize_hex);
        match style {
            InstrumentalStyle::Chicha => {
                let fill = manual.as_deref().unwrap_or(self.look.palette.c);
                let glow = manual.as_deref().unwrap_or(self.look.palette.b);
                instrumental::EqualizerColors {
                    track: color(self.look.palette.a, 45),
                    fill: color(fill, 255),
                    glow: color(glow, 70),
                    ink: color(self.look.palette.a, 255),
                }
            }
            InstrumentalStyle::Cinematic => {
                let fill = manual.as_deref().unwrap_or(self.look.palette.c);
                let glow = manual.as_deref().unwrap_or(self.look.palette.b);
                instrumental::EqualizerColors {
                    track: color(self.look.palette.a, 30),
                    fill: color(fill, 255),
                    glow: color(glow, 55),
                    ink: color(self.look.palette.a, 255),
                }
            }
            InstrumentalStyle::Editorial => {
                let ink = self.editorial.ink_on_background();
                let fill = manual.as_deref().unwrap_or(&self.editorial.accent);
                instrumental::EqualizerColors {
                    track: color(&ink, 38),
                    fill: color(fill, 255),
                    glow: color(fill, 40),
                    ink: color(&ink, 255),
                }
            }
            InstrumentalStyle::Glossy => {
                let ink = self.editorial.glossy_ink();
                let accent = self.editorial.glossy_accent();
                let fill = manual.as_deref().unwrap_or(&accent);
                instrumental::EqualizerColors {
                    track: [255, 255, 255, 24],
                    fill: color(fill, 255),
                    glow: color(fill, 45),
                    ink: color(&ink, 255),
                }
            }
        }
    }

    fn instrumental_label(
        &self,
        style: InstrumentalStyle,
    ) -> (String, crate::LyricFont, f32, String) {
        let size = (self.lyric.h * 0.055).clamp(11.0, 30.0);
        let ui = self
            .ui_font
            .clone()
            .unwrap_or_else(|| self.lyric_font.clone());
        match style {
            InstrumentalStyle::Chicha => (
                "INTERLUDIO".to_string(),
                self.lyric_font.clone(),
                (self.lyric.h * 0.060).clamp(12.0, 32.0),
                self.look.palette.a.to_string(),
            ),
            InstrumentalStyle::Cinematic => (
                "PASAJE INSTRUMENTAL".to_string(),
                ui,
                size,
                self.look.palette.a.to_string(),
            ),
            InstrumentalStyle::Editorial => (
                "PASAJE INSTRUMENTAL".to_string(),
                ui,
                size,
                self.editorial.ink_on_background(),
            ),
            InstrumentalStyle::Glossy => (
                "PASAJE INSTRUMENTAL".to_string(),
                ui,
                size,
                self.editorial.glossy_ink(),
            ),
        }
    }

    /// Avance de la barra de progreso, de 0 a 1.
    pub fn progress_at(&self, t_ms: i64) -> f32 {
        (t_ms as f32 / self.duration_ms as f32).clamp(0.0, 1.0)
    }

    // --- capas -----------------------------------------------------------------

    /// Dibuja la portada con su borde y la ficha documental.
    fn draw_media(&mut self, t_ms: i64) {
        if let Some((art, rect)) = self.artwork.clone() {
            match self.artwork_style {
                ArtworkStyle::Framed => {
                    let pad =
                        (self.spec.width.min(self.spec.height) as f32 * 0.0055).clamp(2.0, 8.0);
                    let cream = [0xF4, 0xEF, 0xE2, 0xFF];
                    // Solo el marco: el interior queda libre para que un PNG
                    // recortado conserve su transparencia.
                    self.canvas.fill_rect(
                        rect.x - pad,
                        rect.y - pad,
                        rect.w + pad * 2.0,
                        pad,
                        cream,
                    );
                    self.canvas.fill_rect(
                        rect.x - pad,
                        rect.y + rect.h,
                        rect.w + pad * 2.0,
                        pad,
                        cream,
                    );
                    self.canvas
                        .fill_rect(rect.x - pad, rect.y, pad, rect.h, cream);
                    self.canvas
                        .fill_rect(rect.x + rect.w, rect.y, pad, rect.h, cream);
                }
                ArtworkStyle::Polaroid => {
                    let side = (rect.w * 0.032).clamp(4.0, 18.0);
                    let bottom = (rect.w * 0.105).clamp(12.0, 56.0);
                    let shadow = (side * 0.55).max(3.0);
                    self.canvas.fill_rect(
                        rect.x - side + shadow,
                        rect.y - side + shadow,
                        rect.w + side * 2.0,
                        rect.h + side + bottom,
                        [0x00, 0x00, 0x00, 120],
                    );
                    let cream = [0xF4, 0xEF, 0xE2, 0xFF];
                    self.canvas.fill_rect(
                        rect.x - side,
                        rect.y - side,
                        rect.w + side * 2.0,
                        side,
                        cream,
                    );
                    self.canvas
                        .fill_rect(rect.x - side, rect.y, side, rect.h, cream);
                    self.canvas
                        .fill_rect(rect.x + rect.w, rect.y, side, rect.h, cream);
                    self.canvas.fill_rect(
                        rect.x - side,
                        rect.y + rect.h,
                        rect.w + side * 2.0,
                        side + bottom,
                        cream,
                    );
                    // Cinta chicha decorativa arriba de la polaroid.
                    let tape_w = rect.w * 0.28;
                    let tape_h = (side * 1.15).max(6.0);
                    self.canvas.fill_rect(
                        rect.x + (rect.w - tape_w) / 2.0,
                        rect.y - side - tape_h * 0.45,
                        tape_w,
                        tape_h,
                        [0xE8, 0x32, 0x6E, 230],
                    );
                }
                ArtworkStyle::Bleed => {}
                ArtworkStyle::Cinematic => {}
            }

            if self.draws_glossy_frame() {
                let ink =
                    parse_hex_color(&self.editorial.glossy_ink()).unwrap_or([0xF4, 0xEF, 0xE2]);
                let min = self.spec.width.min(self.spec.height) as f32;
                let shadow = (min * 0.012).max(6.0);
                for (i, alpha) in [110u8, 70, 40].iter().enumerate() {
                    let off = shadow * (i as f32 + 1.0) / 3.0;
                    self.canvas.fill_rect(
                        rect.x - off * 0.25,
                        rect.y + off * 0.45,
                        rect.w + off * 0.9,
                        rect.h + off * 1.1,
                        [0, 0, 0, *alpha],
                    );
                }
                let edge = (min * 0.002).max(1.0);
                let border = [ink[0], ink[1], ink[2], 110];
                self.canvas.fill_rect(
                    rect.x - edge,
                    rect.y - edge,
                    rect.w + edge * 2.0,
                    edge,
                    border,
                );
                self.canvas.fill_rect(
                    rect.x - edge,
                    rect.y + rect.h,
                    rect.w + edge * 2.0,
                    edge,
                    border,
                );
                self.canvas
                    .fill_rect(rect.x - edge, rect.y, edge, rect.h, border);
                self.canvas
                    .fill_rect(rect.x + rect.w, rect.y, edge, rect.h, border);
            }

            if self.breathe && self.layout != TemplateLayout::SplitPlayer {
                // Zoom lentísimo dentro de la región: el encuadre se recompone
                // en el búfer reutilizable para no invadir el borde ni asignar por frame.
                let p = self.progress_at(t_ms);
                let scale = 1.0 + 0.05 * p;
                if let Some(mut scratch) = self.scratch.take() {
                    scratch.fill([0, 0, 0, 0]);
                    scratch.draw_centered(&art, rect.w / 2.0, rect.h / 2.0, scale, 1.0);
                    self.canvas
                        .draw(&scratch, rect.x as i32, rect.y as i32, 1.0);
                    self.scratch = Some(scratch);
                }
            } else {
                self.canvas.draw(&art, rect.x as i32, rect.y as i32, 1.0);
            }
        }
        if let Some((badge, rect)) = self.badge.clone() {
            self.canvas.draw(&badge, rect.x as i32, rect.y as i32, 1.0);
        }
        if let Some((logo, rect)) = self.editorial_logo.clone() {
            self.canvas.draw(&logo, rect.x as i32, rect.y as i32, 1.0);
        }
        if let Some((artist, rect)) = self.artist.clone() {
            self.canvas
                .draw(&artist, rect.x as i32, rect.y as i32, 0.96);
        }
        if let Some((ficha, rect)) = self.ficha.clone() {
            self.canvas.draw(&ficha, rect.x as i32, rect.y as i32, 1.0);
        }
        if let Some((title, rect)) = self.title.clone() {
            let x = (rect.x + (rect.w - title.width() as f32) / 2.0) as i32;
            self.canvas.draw(&title, x, rect.y as i32, 1.0);
        }
    }

    fn clock_size(&self) -> f32 {
        let base = (self.spec.width.min(self.spec.height) as f32 * 0.026).clamp(12.0, 32.0);
        base * self.editorial.timeline_scale.clamp(0.6, 1.6)
    }

    fn draw_progress(&mut self, t_ms: i64) {
        if self.progress_style == ProgressStyle::Cinematic {
            self.draw_cinematic_progress(t_ms);
            return;
        }
        if self.progress_style == ProgressStyle::Editorial {
            self.draw_editorial_progress(t_ms);
            return;
        }
        let p = self.progress_at(t_ms);
        let region = self.progress;

        // Los tiempos van a los costados, dentro de la barra: así la ficha tiene
        // aire arriba y no se pisan. El margen escala con el tamaño del texto.
        let inset = (self.clock_size() * 3.4).min(region.w * 0.22);
        let wave_x = region.x + inset;
        let wave_w = (region.w - inset * 2.0).max(10.0);

        if self.waveform.is_empty() {
            self.canvas
                .fill_rect(wave_x, region.y, wave_w, region.h, [0x2A, 0x2A, 0x2A, 0xFF]);
            self.canvas
                .fill_rect(wave_x, region.y, wave_w * p, region.h, LIME);
        } else {
            let n = self.waveform.len();
            let pitch = wave_w / n as f32;
            let bar = (pitch * 0.55).max(1.5);

            for (i, value) in self.waveform.iter().enumerate() {
                let played = (i as f32 / n as f32) <= p;
                let h = (value * region.h).max(1.5);
                let x = wave_x + i as f32 * pitch;
                let y = region.y + (region.h - h) / 2.0;
                let color = if played {
                    LIME
                } else {
                    [0x55, 0x55, 0x50, 0xFF]
                };
                self.canvas.fill_rect(x, y, bar, h, color);
            }
        }

        let elapsed = clock(t_ms.max(0));
        let total = clock(self.duration_ms);
        if let Some(art) = self.small_text(&elapsed) {
            let y = region.y + (region.h - art.height() as f32) / 2.0;
            self.canvas.draw(&art, region.x as i32, y as i32, 0.9);
        }
        if let Some(art) = self.small_text(&total) {
            let x = (region.x + region.w - art.width() as f32) as i32;
            let y = region.y + (region.h - art.height() as f32) / 2.0;
            self.canvas.draw(&art, x, y as i32, 0.9);
        }
    }

    /// Barra discreta: una línea fina y los tiempos, sin onda.
    fn draw_cinematic_progress(&mut self, t_ms: i64) {
        let p = self.progress_at(t_ms);
        let region = self.progress;
        let line_y = region.y + region.h * 0.82;
        let thickness = (region.h * 0.09).max(1.5);
        self.canvas
            .fill_rect(region.x, line_y, region.w, thickness, [255, 255, 255, 38]);
        self.canvas.fill_rect(
            region.x,
            line_y,
            region.w * p,
            thickness,
            hex_rgba(self.look.palette.c),
        );
        if let Some(art) = self.cinematic_text(&clock(t_ms.max(0))) {
            let y = region.y + (region.h * 0.55 - art.height() as f32).max(0.0) / 2.0;
            self.canvas.draw(&art, region.x as i32, y as i32, 0.85);
        }
        let total = clock(self.duration_ms);
        if let Some(art) = self.cinematic_text(&total) {
            let x = (region.x + region.w - art.width() as f32) as i32;
            let y = region.y + (region.h * 0.55 - art.height() as f32).max(0.0) / 2.0;
            self.canvas.draw(&art, x, y as i32, 0.55);
        }
    }

    /// Barra editorial: glifo de pausa, tiempos y línea de acento.
    fn draw_editorial_progress(&mut self, t_ms: i64) {
        let p = self.progress_at(t_ms);
        let region = self.progress;
        let ink = parse_hex_color(&self.editorial.ink_on_background()).unwrap_or([16, 16, 16]);
        let accent = self.editorial.accent_rgba();
        let scale = self.editorial.timeline_scale.clamp(0.6, 1.6);
        let glyph = (region.h * 0.82 * scale)
            .min(region.w * 0.09 * scale)
            .min(region.h * 1.15)
            .max(12.0);
        let gx = region.x;
        let gy = region.y + (region.h - glyph) / 2.0;
        let border = (glyph * 0.09).max(1.5);
        let ink_rgba = [ink[0], ink[1], ink[2], 230];
        self.canvas.fill_rect(gx, gy, glyph, border, ink_rgba);
        self.canvas
            .fill_rect(gx, gy + glyph - border, glyph, border, ink_rgba);
        self.canvas.fill_rect(gx, gy, border, glyph, ink_rgba);
        self.canvas
            .fill_rect(gx + glyph - border, gy, border, glyph, ink_rgba);

        let bar_w = (glyph * 0.12).max(2.0);
        let bar_h = glyph * 0.42;
        let bar_gap = glyph * 0.14;
        let center = gx + glyph / 2.0;
        let bar_y = gy + (glyph - bar_h) / 2.0;
        self.canvas
            .fill_rect(center - bar_gap / 2.0 - bar_w, bar_y, bar_w, bar_h, accent);
        self.canvas
            .fill_rect(center + bar_gap / 2.0, bar_y, bar_w, bar_h, accent);

        let size = (region.h * 0.40 * scale).clamp(9.0, 32.0);
        let color = rgb_hex(ink);
        let elapsed =
            self.editorial_text_art(&clock(t_ms.max(0)), size, 500, &color, region.w * 0.22);
        let total =
            self.editorial_text_art(&clock(self.duration_ms), size, 500, &color, region.w * 0.22);
        let gap = (glyph * 0.5).max(8.0);
        let mut line_start = gx + glyph + gap;
        if let Some(art) = elapsed {
            let y = region.y + (region.h - art.height() as f32) / 2.0;
            self.canvas.draw(&art, line_start as i32, y as i32, 0.9);
            line_start += art.width() as f32 + gap;
        }
        let mut line_end = region.x + region.w;
        if let Some(art) = total {
            let x = region.x + region.w - art.width() as f32;
            let y = region.y + (region.h - art.height() as f32) / 2.0;
            self.canvas.draw(&art, x as i32, y as i32, 0.65);
            line_end = x - gap;
        }
        let thickness = (region.h * 0.07 * scale).max(1.5);
        let line_y = region.y + region.h / 2.0 - thickness / 2.0;
        let line_w = (line_end - line_start).max(10.0);
        self.canvas.fill_rect(
            line_start,
            line_y,
            line_w,
            thickness,
            [ink[0], ink[1], ink[2], 70],
        );
        self.canvas
            .fill_rect(line_start, line_y, line_w * p, thickness, accent);
    }

    /// Texto pequeño con la tipografía de interfaz, para la barra cinematográfica.
    fn cinematic_text(&mut self, text: &str) -> Option<Arc<Raster>> {
        let size = (self.clock_size() * 0.8).clamp(10.0, 24.0);
        let (family, weight) = self
            .ui_font
            .as_ref()
            .map(|font| (font.family.clone(), font.weight))
            .unwrap_or_else(|| (self.lyric_font.family.clone(), self.lyric_font.weight));
        let key = format!("c{}|{text}", size.round() as i32);
        if !self.cache.contains_key(&key) {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="80"><text x="2" y="{}" font-family="{}" font-weight="{}" font-size="{size}" letter-spacing="1.5" fill="#D8D2E8">{}</text></svg>"##,
                size * 1.25,
                font_family(&family),
                weight,
                escape_xml(text)
            );
            let full = rasterize(&self.fonts, &svg).ok()?;
            let (bx, by, bw, bh) = full.ink_bbox()?;
            let cropped = full.crop(bx as i32, by as i32, bw, bh)?;
            self.cache_put(
                key.clone(),
                CachedArt {
                    raster: Arc::new(cropped),
                    wipe: None,
                    words: None,
                },
            );
        }
        self.cache.get(&key).map(|entry| entry.raster.clone())
    }

    /// Texto pequeño y estático, como los tiempos de la barra.
    fn small_text(&mut self, text: &str) -> Option<Arc<Raster>> {
        let size = self.clock_size();
        let key = format!("s{}|{text}", size.round() as i32);
        if !self.cache.contains_key(&key) {
            let svg = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="80">
  <text x="2" y="{}" font-family="Sniglet" font-weight="800" font-size="{size}" fill="#C9C3B4">{}</text>
</svg>"##,
                size * 1.25,
                escape_xml(text)
            );
            let full = match rasterize(&self.fonts, &svg) {
                Ok(r) => r,
                Err(_) => {
                    self.warn("los tiempos de la barra no se pudieron rasterizar");
                    return None;
                }
            };
            let (bx, by, bw, bh) = full.ink_bbox()?;
            let cropped = full.crop(bx as i32, by as i32, bw, bh)?;
            self.cache_put(
                key.clone(),
                CachedArt {
                    raster: Arc::new(cropped),
                    wipe: None,
                    words: None,
                },
            );
        }
        self.cache.get(&key).map(|entry| entry.raster.clone())
    }

    fn draw_sticker(&mut self) {
        let Some((art, rect)) = self.sticker.clone() else {
            return;
        };
        self.canvas.draw(&art, rect.x as i32, rect.y as i32, 0.96);
    }

    fn draw_corner_wordmark(&mut self) {
        let Some((art, rect)) = self.wordmark.clone() else {
            return;
        };
        self.canvas.draw(&art, rect.x as i32, rect.y as i32, 0.92);
    }

    fn draw_active(&mut self, text: &str, _since_ms: i64, progress: f32) -> i32 {
        // La línea activa se ve desde el primer fotograma en que la máquina de
        // estados la considera activa; no hay fundido de entrada.
        let p = 1.0f32;
        let progress = progress.clamp(0.0, 1.0);
        // La línea aparece en su posición definitiva: sin desplazamiento de
        // entrada que pueda confundirse con un cambio de línea.
        let offset = 0;
        let lyric = self.lyric;
        let size = self.active_size();
        let mut bottom = (lyric.y + lyric.h * 0.34) as i32;

        if let Some(line) = self.line_art(text, Variant::Active, size) {
            let art = line.raster.as_ref();
            let x = self.lyric_x(art.width() as f32);
            let y = (lyric.y + lyric.h * 0.34) as i32 - offset;

            // Capa pendiente: la línea completa, atenuada. El barrido pinta
            // encima la misma textura, así que no hay desalineación entre la
            // parte cantada y la que falta.
            if self.highlight.is_animated() {
                self.canvas.draw(art, x, y, p * 0.20);
                match self.highlight {
                    HighlightMode::Word => {
                        if let Some(words) = line.words.as_deref() {
                            self.draw_word_highlight_line(art, words, x, y, p, progress);
                        } else {
                            self.draw_wipe_line(Wipe {
                                art,
                                x,
                                y,
                                opacity: p,
                                progress,
                                split: line.wipe,
                            });
                        }
                    }
                    _ => self.draw_wipe_line(Wipe {
                        art,
                        x,
                        y,
                        opacity: p,
                        progress,
                        split: line.wipe,
                    }),
                }
            } else {
                self.canvas.draw(art, x, y, p);
            }
            bottom = y + art.height() as i32;

            // El subrayado crece con el avance en el barrido; en el resaltado
            // completo aparece con la línea, como antes.
            let underline_alpha = if self.highlight.is_animated() {
                p * progress
            } else {
                p
            };
            if underline_alpha > 0.02 {
                match self.look.underline {
                    Underline::None => {}
                    Underline::Brush => {
                        let brush_width = (art.width() as f32 * 0.88).round() as u32;
                        if let Some(brush) = self.underline_art(brush_width, size) {
                            let bx = x + (art.width() as i32 - brush.width() as i32) / 2;
                            let by = y + art.height() as i32 + (size * 0.005) as i32;
                            self.canvas.draw(&brush, bx, by, underline_alpha * 0.7);
                        }
                    }
                    Underline::Thin => {
                        let w = art.width() as f32 * 0.86;
                        let thickness = (size * 0.035).max(3.0);
                        let bx = x as f32 + (art.width() as f32 - w) / 2.0;
                        let by = y as f32 + art.height() as f32 + (size * 0.06);
                        let color = hex_rgba(self.look.palette.c);
                        self.canvas.fill_rect(bx, by, w, thickness, color);
                    }
                }
            }
        }

        bottom
    }

    /// Recorta la capa activa para que el color avance de izquierda a derecha.
    ///
    /// Si la línea se partió en dos renglones, el avance respeta el orden de
    /// lectura: primero el renglón de arriba, después el de abajo. No hay
    /// tiempos por palabra en el LRC, así que la proporción se calcula por
    /// caracteres, igual que en KumbiaTag.
    fn draw_wipe_line(&mut self, wipe: Wipe<'_>) {
        let Wipe {
            art,
            x,
            y,
            opacity,
            progress,
            split,
        } = wipe;
        if progress <= 0.0 {
            return;
        }
        // El corte viene precomputado en `line_art` (hueco real entre
        // renglones + proporción por caracteres): escanearlo por fotograma
        // era el coste fijo del barrido. Sin corte (una línea) se dibuja entero.
        let Some((split, share)) = split else {
            self.canvas.draw_wipe(art, x, y, opacity, progress);
            return;
        };
        let top = art.crop(0, 0, art.width(), split);
        let bottom = art.crop(0, split as i32, art.width(), art.height() - split);
        let top_progress = (progress / share).clamp(0.0, 1.0);
        let bottom_progress = ((progress - share) / (1.0 - share)).clamp(0.0, 1.0);
        if let Some(top) = top {
            self.canvas.draw_wipe(&top, x, y, opacity, top_progress);
        }
        if let Some(bottom) = bottom {
            self.canvas
                .draw_wipe(&bottom, x, y + split as i32, opacity, bottom_progress);
        }
    }

    /// Resaltado palabra por palabra: cada palabra aparece completa en su
    /// turno, en orden de lectura, y la siguiente se enciende cuando empieza
    /// la suya. Sin recorte parcial: el avance es un salto entre palabras y su
    /// peso es el ancho visible de cada una.
    fn draw_word_highlight_line(
        &mut self,
        art: &Raster,
        words: &[WordRect],
        x: i32,
        y: i32,
        opacity: f32,
        progress: f32,
    ) {
        if progress <= 0.0 || words.is_empty() {
            return;
        }
        let total: f32 = words.iter().map(|word| word.w.max(1) as f32).sum();
        let reached = progress.clamp(0.0, 1.0) * total;
        let mut start = 0.0;
        for word in words {
            if start > reached + f32::EPSILON {
                break;
            }
            if let Some(part) = art.crop(word.x as i32, word.y as i32, word.w, word.h) {
                let px = x + word.x as i32;
                let py = y + word.y as i32;
                self.canvas.draw(&part, px, py, opacity);
            }
            start += word.w.max(1) as f32;
        }
    }

    /// Dibuja la línea siguiente. `min_top` evita que choque con una activa que
    /// ocupa dos renglones.
    fn draw_next(&mut self, text: &str, min_top: i32) {
        let lyric = self.lyric;
        let size = self.active_size() * 0.52;

        if let Some(line) = self.line_art(text, Variant::Next, size) {
            let art = line.raster.as_ref();
            let x = self.lyric_x(art.width() as f32);
            let mut y = (self.next_base() as i32).max(min_top);
            // Si la siguiente va en dos renglones, se sube lo justo para no
            // salir de la región. Si aun así invade la activa, se omite.
            let bottom = (lyric.y + lyric.h) as i32;
            if y + art.height() as i32 > bottom {
                y = bottom - art.height() as i32;
            }
            if y < min_top {
                self.warn("la línea siguiente no cabe en la región y se omite");
                return;
            }
            self.canvas.draw(art, x, y, 0.45);
        }
    }

    fn draw_prev(&mut self, cue: Option<kumbia_core::Cue>) {
        self.draw_prev_faded(cue, 0.28);
    }

    fn draw_prev_faded(&mut self, cue: Option<kumbia_core::Cue>, opacity: f32) {
        let Some(cue) = cue else { return };
        if cue.text.is_empty() || opacity <= 0.0 {
            return;
        }
        let lyric = self.lyric;
        let size = self.active_size() * 0.40;

        if let Some(line) = self.line_art(&cue.text, Variant::Next, size) {
            let art = line.raster.as_ref();
            let x = self.lyric_x(art.width() as f32);
            let y = self.prev_top() as i32;
            // La anterior también puede venir en dos renglones: sin este freno
            // se metía unos veinte píxeles dentro de la línea activa.
            if y + art.height() as i32 > (lyric.y + lyric.h * 0.30) as i32 {
                self.warn("la línea anterior no cabe como contexto y se omite");
                return;
            }
            self.canvas.draw(art, x, y, opacity);
        }
    }

    /// Cierre del canal: el wordmark entra mientras la nota se va.
    fn draw_outro(&mut self, t_ms: i64) {
        let since = t_ms - (self.duration_ms - OUTRO_MS);
        let p = (since as f32 / 400.0).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - p).powi(2);

        if let Some(note) = self.note.clone() {
            let base = self.lyric.h * 0.42;
            let fit = base / note.height() as f32;
            let scale = fit * (1.0 - 0.10 * eased);
            let cx = self.lyric.x + self.lyric.w / 2.0;
            let cy = self.lyric.y + self.lyric.h * 0.42;
            self.canvas.draw_centered(&note, cx, cy, scale, 1.0 - eased);
        }

        let Some(art) = self.outro_wordmark.clone() else {
            return;
        };
        let cx = self.lyric.x + self.lyric.w / 2.0;
        let cy = self.lyric.y + self.lyric.h * 0.42;
        let scale = 0.92 + 0.08 * eased;
        self.canvas.draw_centered(&art, cx, cy, scale, eased);
    }

    // --- preparación -----------------------------------------------------------

    /// Prepara el fondo: collage, pizarra y borde pintado.
    ///
    /// El asset viaja embebido y se adapta al tamaño de salida. Si el SVG no se
    /// pudiera interpretar, cae a un fondo plano para no romper el render.
    fn build_board(&self, skin: &Skin) -> Raster {
        if self.glossy {
            return self.build_glossy_board(None, None);
        }
        if self.backdrop == BackdropMode::Editorial {
            return self.build_editorial_board();
        }
        let overlay = rasterize_sized(
            &self.fonts,
            &skin.board_svg,
            self.spec.width,
            self.spec.height,
        );
        match (self.backdrop, overlay) {
            (BackdropMode::AmbientArtwork, Ok(fg)) => {
                let mut bg = Raster::new(self.spec.width, self.spec.height);
                bg.fill(BG);
                bg.draw(&fg, 0, 0, 1.0);
                bg
            }
            (_, Ok(fg)) => fg,
            (_, Err(_)) => self.fallback_board(),
        }
    }

    /// Compone el fondo ambiental usando la portada difuminada debajo de la piel SVG.
    /// Construye el fondo degradado de las plantillas cinematográficas.
    ///
    /// Si la paleta es `auto`, extrae uno o dos acentos de la portada; si no
    /// hay portada o la extracción no da un color útil, cae al violeta oscuro
    /// del sistema. Los colores manuales ganan sobre ambos.
    fn build_gradient_board(&self, artwork: Option<&Raster>) -> Raster {
        let (top, glow) = gradient_colors(&self.gradient, artwork);
        let intensity = self.gradient.intensity.clamp(0.15, 1.0);
        let (x1, y1, x2, y2) = self.gradient.direction.vector();
        let (cx, cy) = self
            .artwork_region
            .map(|r| {
                (
                    ((r.x + r.w / 2.0) / self.spec.width as f32).clamp(0.1, 0.9),
                    ((r.y + r.h / 2.0) / self.spec.height as f32).clamp(0.1, 0.9),
                )
            })
            .unwrap_or((0.62, 0.4));
        let glow_alpha = 0.25 + intensity * 0.55;
        let mid_alpha = glow_alpha * 0.28;
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}">
  <defs>
    <linearGradient id="g" x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}">
      <stop offset="0%" stop-color="{top}"/>
      <stop offset="55%" stop-color="#0A0712"/>
      <stop offset="100%" stop-color="#030208"/>
    </linearGradient>
    <radialGradient id="r" cx="{cx}" cy="{cy}" r="0.78">
      <stop offset="0%" stop-color="{glow}" stop-opacity="{glow_alpha:.2}"/>
      <stop offset="62%" stop-color="{glow}" stop-opacity="{mid_alpha:.2}"/>
      <stop offset="100%" stop-color="{glow}" stop-opacity="0"/>
    </radialGradient>
    <radialGradient id="v" cx="0.5" cy="0.45" r="0.8">
      <stop offset="55%" stop-color="#000000" stop-opacity="0"/>
      <stop offset="100%" stop-color="#000000" stop-opacity="0.55"/>
    </radialGradient>
  </defs>
  <rect width="{w}" height="{h}" fill="url(#g)"/>
  <rect width="{w}" height="{h}" fill="url(#r)"/>
  <rect width="{w}" height="{h}" fill="url(#v)"/>
</svg>"##,
            w = self.spec.width,
            h = self.spec.height,
            top = escape_xml(&top),
            glow = escape_xml(&glow),
            cx = cx,
            cy = cy,
            x1 = x1,
            y1 = y1,
            x2 = x2,
            y2 = y2,
        );
        match rasterize_sized(&self.fonts, &svg, self.spec.width, self.spec.height) {
            Ok(board) => board,
            Err(_) => {
                self.warn("el fondo degradado no se pudo rasterizar; se usa el fondo liso");
                self.fallback_board()
            }
        }
    }

    /// Rectángulo del panel de la fotografía (color de apoyo).
    fn editorial_panel(&self) -> Pixels {
        let (w, h) = (self.spec.width as f32, self.spec.height as f32);
        if w >= h {
            let right = self
                .artwork_region
                .map(|r| r.x * 2.0 + r.w)
                .unwrap_or(w * 0.34);
            Pixels {
                x: 0.0,
                y: 0.0,
                w: right.clamp(w * 0.24, w * 0.46),
                h,
            }
        } else {
            let bottom = self
                .artwork_region
                .map(|r| r.y * 2.0 + r.h)
                .unwrap_or(h * 0.42);
            Pixels {
                x: 0.0,
                y: 0.0,
                w,
                h: bottom.clamp(h * 0.26, h * 0.55),
            }
        }
    }

    /// Fondo de la familia Editorial: panel de foto, bloque de color, línea
    /// de acento y retícula de puntos.
    fn build_editorial_board(&self) -> Raster {
        let (bg, support, accent) = self.editorial.resolved();
        let ink = parse_hex_color(&self.editorial.ink_on_background()).unwrap_or([16, 16, 16]);
        let panel = self.editorial_panel();
        let horizontal = self.spec.width >= self.spec.height;
        let (w, h) = (self.spec.width as f32, self.spec.height as f32);
        let line = if horizontal {
            (w * 0.0026).max(2.0)
        } else {
            (h * 0.0016).max(2.0)
        };
        let mut shapes = String::new();
        if horizontal {
            shapes.push_str(&format!(
                r#"<rect x="0" y="0" width="{pw}" height="{h}" fill="{support}"/>
<rect x="{px}" y="0" width="{line}" height="{h}" fill="{accent}"/>"#,
                pw = panel.w,
                h = h,
                support = rgb_hex(support),
                px = panel.w - line / 2.0,
                line = line,
                accent = rgb_hex(accent),
            ));
        } else {
            shapes.push_str(&format!(
                r#"<rect x="0" y="0" width="{w}" height="{ph}" fill="{support}"/>
<rect x="0" y="{py}" width="{w}" height="{line}" fill="{accent}"/>"#,
                w = w,
                ph = panel.h,
                support = rgb_hex(support),
                py = panel.h - line / 2.0,
                line = line,
                accent = rgb_hex(accent),
            ));
        }

        // La retícula es parte de la composición horizontal. En la vertical
        // ocupaba el espacio reservado al disco/logo, que se elimina.
        if horizontal {
            let dot_r = (w.min(h) * 0.0035).clamp(1.5, 4.0);
            let dot_gap = dot_r * 4.6;
            let dx = panel.w + w * 0.022;
            let dy = h * 0.16;
            let ink_hex = rgb_hex(ink);
            for row in 0..3 {
                for col in 0..3 {
                    shapes.push_str(&format!(
                        r#"<circle cx="{cx}" cy="{cy}" r="{r}" fill="{ink}" opacity="0.5"/>"#,
                        cx = dx + col as f32 * dot_gap,
                        cy = dy + row as f32 * dot_gap,
                        r = dot_r,
                        ink = ink_hex,
                    ));
                }
            }
        }

        let square = (w.min(h) * 0.009).clamp(6.0, 14.0);
        let (sx, sy) = if horizontal {
            (w * 0.018, h * 0.91)
        } else {
            (w * 0.07, panel.h - h * 0.055)
        };
        shapes.push_str(&format!(
            r#"<rect x="{sx}" y="{sy}" width="{square}" height="{square}" fill="{accent}"/>"#,
            sx = sx,
            sy = sy,
            square = square,
            accent = rgb_hex(accent),
        ));

        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}">
<rect width="{w}" height="{h}" fill="{bg}"/>
{shapes}</svg>"#,
            w = self.spec.width,
            h = self.spec.height,
            bg = rgb_hex(bg),
            shapes = shapes,
        );
        match rasterize_sized(&self.fonts, &svg, self.spec.width, self.spec.height) {
            Ok(board) => board,
            Err(_) => {
                self.warn("el fondo editorial no se pudo rasterizar; se usa el fondo liso");
                let mut board = Raster::new(self.spec.width, self.spec.height);
                board.fill([bg[0], bg[1], bg[2], 255]);
                board
            }
        }
    }

    /// Texto corto ya recortado a su tinta, para metadatos y tiempos.
    fn editorial_text_art(
        &self,
        text: &str,
        size: f32,
        weight: u16,
        color: &str,
        max_w: f32,
    ) -> Option<Raster> {
        self.text_art_spaced(text, size, weight, color, max_w, 0.6)
    }

    /// Como [`Self::editorial_text_art`], con separación entre letras a medida
    /// para rótulos pequeños en mayúsculas y pestañas.
    fn text_art_spaced(
        &self,
        text: &str,
        size: f32,
        weight: u16,
        color: &str,
        max_w: f32,
        spacing: f32,
    ) -> Option<Raster> {
        let text = text.trim();
        if text.is_empty() || max_w <= 1.0 || size <= 0.0 {
            return None;
        }
        let family = font_family(&self.lyric_font.family);
        let chars = text.chars().count() as f32;
        let width = if (spacing - 0.6).abs() < 1e-6 {
            ((chars + 4.0) * size).max(600.0)
        } else {
            ((chars + 4.0) * size + spacing.abs() * chars).max(600.0)
        };
        let height = (size * 2.0).max(20.0);
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}">
  <text x="4" y="{baseline}" font-family="{family}" font-weight="{weight}"
        font-size="{size}" letter-spacing="{spacing}" fill="{color}">{text}</text>
</svg>"##,
            width = width,
            height = height,
            baseline = size * 1.4,
            family = family,
            weight = weight,
            size = size,
            spacing = spacing,
            color = color,
            text = escape_xml(text),
        );
        let first = rasterize(&self.fonts, &svg).ok()?;
        let (_, _, w, _) = first.ink_bbox()?;
        let scale = (max_w / w as f32).min(1.0);
        let full = if (scale - 1.0).abs() > f32::EPSILON {
            rasterize_scaled(&self.fonts, &svg, scale).ok()?
        } else {
            first
        };
        let (bx, by, bw, bh) = full.ink_bbox()?;
        full.crop(bx as i32, by as i32, bw, bh)
    }

    /// Título y artista de la canción sobre la barra editorial.
    fn build_editorial_track(&self, meta: &Meta, region: Pixels) -> Option<TrackArt> {
        let ink = if self.glossy {
            self.editorial.glossy_ink()
        } else {
            self.editorial.ink_on_background()
        };
        let base = (self.spec.height as f32 * 0.033).clamp(20.0, 52.0)
            * self.editorial.title_scale.clamp(0.6, 1.6)
            * self.group_scale();
        let title_color = self.meta_color(MetaField::Title, &ink);
        let title = clean(&meta.title)
            .and_then(|text| self.editorial_text_art(text, base, 800, &title_color, region.w));
        let artist_size = base * 0.52 * self.editorial.artist_scale.clamp(0.6, 1.6);
        let artist_color = self.meta_color(MetaField::Artist, &ink);
        let artist = clean(&meta.artist).and_then(|text| {
            self.editorial_text_art(text, artist_size, 600, &artist_color, region.w)
        });
        if title.is_none() && artist.is_none() {
            return None;
        }
        Some(TrackArt {
            region,
            title: title.map(Arc::new),
            artist: artist.map(Arc::new),
        })
    }

    fn draw_editorial_track(&mut self) {
        let Some(track) = self.track.clone() else {
            return;
        };
        let gap = (track.region.h * 0.10).max(3.0);
        let mut bottom = track.region.y + track.region.h;
        if let Some(artist) = track.artist {
            bottom -= artist.height() as f32;
            self.canvas
                .draw(&artist, track.region.x as i32, bottom as i32, 0.72);
            bottom -= gap;
        }
        if let Some(title) = track.title {
            bottom -= title.height() as f32;
            let y = bottom.max(track.region.y);
            self.canvas
                .draw(&title, track.region.x as i32, y as i32, 1.0);
        }
    }

    /// Rasteriza y cachea un texto pequeño del reproductor.
    fn cached_editorial_text(
        &mut self,
        key: String,
        text: &str,
        size: f32,
        weight: u16,
        color: &str,
        max_w: f32,
    ) -> Option<Arc<Raster>> {
        if let Some(art) = self.cache.get(&key) {
            return Some(art.raster.clone());
        }
        let art = Arc::new(self.editorial_text_art(text, size, weight, color, max_w)?);
        self.cache_put(
            key,
            CachedArt {
                raster: art.clone(),
                wipe: None,
                words: None,
            },
        );
        Some(art)
    }

    /// Reproductor del panel derecho de Retrato: canción, tiempos, onda,
    /// controles y volumen. Sin caja ni fondo propio.
    fn draw_split_player(&mut self, t_ms: i64) {
        let region = self.progress;
        let accent_hex = self.editorial.glossy_accent();
        let accent = parse_hex_color(&accent_hex).unwrap_or([0xD9, 0x3A, 0x6E]);
        let ink_hex = "#F2F2F2";
        let top_y = region.y + region.h * 0.06;

        if let Some(now) = self
            .split_header
            .as_ref()
            .and_then(|header| header.now_playing.clone())
        {
            self.canvas.draw(&now, region.x as i32, top_y as i32, 1.0);
        }

        let time = format!("{} / {}", clock(t_ms.max(0)), clock(self.duration_ms));
        let time_size = (self.spec.height as f32 * 0.017).clamp(10.0, 22.0)
            * self.editorial.timeline_scale.clamp(0.6, 1.6);
        if let Some(art) = self.cached_editorial_text(
            format!("retrato|time|{time}|{time_size:.1}"),
            &time,
            time_size,
            500,
            "#C8C8C8",
            region.w * 0.4,
        ) {
            let x = region.x + region.w - art.width() as f32;
            self.canvas.draw(&art, x as i32, top_y as i32, 0.9);
        }

        let wave_y = region.y + region.h * 0.32;
        let wave_h = region.h * 0.20;
        let p = self.progress_at(t_ms);
        let unplayed = [0x3A, 0x3A, 0x3A, 255];
        if self.waveform.is_empty() {
            let thickness = (region.h * 0.012).max(1.0);
            let line_y = wave_y + wave_h / 2.0;
            self.canvas
                .fill_rect(region.x, line_y, region.w, thickness, unplayed);
            self.canvas.fill_rect(
                region.x,
                line_y,
                region.w * p,
                thickness,
                [accent[0], accent[1], accent[2], 255],
            );
        } else {
            let n = self.waveform.len();
            let pitch = region.w / n as f32;
            let bar_w = (pitch * 0.55).max(1.5);
            for (index, peak) in self.waveform.iter().enumerate() {
                let h = (peak.clamp(0.0, 1.0) * wave_h).max(1.0);
                let x = region.x + index as f32 * pitch;
                let y = wave_y + (wave_h - h) / 2.0;
                let color = if index as f32 <= p * n as f32 {
                    [accent[0], accent[1], accent[2], 255]
                } else {
                    unplayed
                };
                self.canvas.fill_rect(x, y, bar_w, h, color);
            }
        }
        let playhead_x = region.x + region.w * p;
        self.canvas
            .fill_rect(playhead_x - 1.0, wave_y, 2.0, wave_h, [255, 255, 255, 180]);

        let controls_y = region.y + region.h * 0.68;
        let icon_size = (region.h * 0.11).clamp(12.0, 26.0);
        let mut x = region.x;
        for name in ["prev", "pause", "next"] {
            if let Some(art) = self.cached_icon(name, ink_hex, icon_size) {
                let y = controls_y - art.height() as f32 / 2.0;
                self.canvas.draw(&art, x as i32, y as i32, 0.95);
            }
            x += icon_size * 1.8;
        }
        if let Some(art) = self.cached_icon("speaker", ink_hex, icon_size * 0.85) {
            let x = region.x + region.w - art.width() as f32;
            let y = controls_y - art.height() as f32 / 2.0;
            self.canvas.draw(&art, x as i32, y as i32, 0.8);
        }
    }

    /// Barra de transporte del reproductor glossy: controles, pista, progreso
    /// y volumen. Son formas decorativas; el video no necesita interacción.
    fn draw_glossy_player(&mut self, t_ms: i64) {
        let ink_hex = self.editorial.glossy_ink();
        let ink = parse_hex_color(&ink_hex).unwrap_or([0xF4, 0xEF, 0xE2]);
        let accent_hex = self.editorial.glossy_accent();
        let accent = parse_hex_color(&accent_hex).unwrap_or(ink);
        let (w, h) = (self.spec.width as f32, self.spec.height as f32);
        let horizontal = w >= h;
        let bar_top = self.glossy_bar_top();
        let bar_bottom = self.glossy_bar_bottom();
        let bar_center = (bar_top + bar_bottom) / 2.0;

        let icon_size = if horizontal {
            (h * 0.020).clamp(14.0, 34.0)
        } else {
            (h * 0.012).clamp(12.0, 24.0)
        };
        let mut x = if horizontal { w * 0.045 } else { w * 0.06 };
        for name in ["prev", "pause", "next"] {
            if let Some(art) = self.cached_icon(name, &ink_hex, icon_size) {
                let y = bar_center - art.height() as f32 / 2.0;
                self.canvas.draw(&art, x as i32, y as i32, 0.95);
            }
            x += icon_size * 1.55;
        }

        let region = self.progress;
        let p = self.progress_at(t_ms);
        let line_y = region.y + region.h / 2.0;
        let thickness = (region.h * 0.08).max(1.5);
        let unplayed = [ink[0], ink[1], ink[2], 55];
        self.canvas.fill_rect(
            region.x,
            line_y - thickness / 2.0,
            region.w,
            thickness,
            unplayed,
        );
        self.canvas.fill_rect(
            region.x,
            line_y - thickness / 2.0,
            region.w * p,
            thickness,
            [accent[0], accent[1], accent[2], 255],
        );
        let knob = thickness * 3.0;
        self.canvas.fill_rect(
            region.x + region.w * p - knob / 2.0,
            line_y - knob / 2.0,
            knob,
            knob,
            [accent[0], accent[1], accent[2], 255],
        );

        let time_size = (h * 0.017).clamp(9.0, 22.0);
        let gap = (w * 0.006).max(8.0);
        let elapsed = clock(t_ms.max(0));
        if let Some(art) = self.cached_editorial_text(
            format!("gte|{elapsed}|{time_size:.1}"),
            &elapsed,
            time_size,
            500,
            &ink_hex,
            region.w * 0.3,
        ) {
            let x = region.x - art.width() as f32 - gap;
            let y = line_y - art.height() as f32 / 2.0;
            self.canvas.draw(&art, x as i32, y as i32, 0.75);
        }
        let total = clock(self.duration_ms);
        if let Some(art) = self.cached_editorial_text(
            format!("gtt|{total}|{time_size:.1}"),
            &total,
            time_size,
            500,
            &ink_hex,
            region.w * 0.3,
        ) {
            let y = line_y - art.height() as f32 / 2.0;
            self.canvas
                .draw(&art, (region.x + region.w + gap) as i32, y as i32, 0.55);
        }

        if horizontal {
            let vol_icon = icon_size * 0.85;
            if let Some(art) = self.cached_icon("speaker", &ink_hex, vol_icon) {
                let x = w * 0.865;
                let y = bar_center - art.height() as f32 / 2.0;
                self.canvas.draw(&art, x as i32, y as i32, 0.8);
            }
            let line_x = w * 0.895;
            let line_w = w * 0.055;
            let vol_y = bar_center;
            self.canvas.fill_rect(
                line_x,
                vol_y - 1.0,
                line_w,
                2.0,
                [ink[0], ink[1], ink[2], 55],
            );
            let vol_knob = 3.0;
            self.canvas.fill_rect(
                line_x + line_w * 0.72 - vol_knob / 2.0,
                vol_y - vol_knob / 2.0,
                vol_knob,
                vol_knob,
                [ink[0], ink[1], ink[2], 200],
            );
        } else {
            let vol_icon = icon_size * 0.8;
            if let Some(art) = self.cached_icon("speaker", &ink_hex, vol_icon) {
                let x = w * 0.935;
                let y = bar_center - art.height() as f32 / 2.0;
                self.canvas.draw(&art, x as i32, y as i32, 0.8);
            }
        }
    }

    /// Icono vectorial cacheado para la barra de transporte.
    fn cached_icon(&mut self, name: &str, color: &str, size: f32) -> Option<Arc<Raster>> {
        let key = format!("ic|{name}|{color}|{size:.1}");
        if let Some(art) = self.cache.get(&key) {
            return Some(art.raster.clone());
        }
        let body = match name {
            "pause" => {
                r#"<rect x="10" y="7" width="4" height="18" rx="1"/><rect x="18" y="7" width="4" height="18" rx="1"/>"#
            }
            "prev" => {
                r#"<path d="M24 6 L10 16 L24 26 Z"/><rect x="6" y="6" width="2.5" height="20" rx="0.6"/>"#
            }
            "next" => {
                r#"<path d="M8 6 L22 16 L8 26 Z"/><rect x="24" y="6" width="2.5" height="20" rx="0.6"/>"#
            }
            "speaker" => r#"<path d="M4 12 H9 L16 5 V27 L9 20 H4 Z"/>"#,
            _ => return None,
        };
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 32 32" fill="{color}">{body}</svg>"#
        );
        let full = rasterize(&self.fonts, &svg).ok()?;
        let (bx, by, bw, bh) = full.ink_bbox()?;
        let art = Arc::new(full.crop(bx as i32, by as i32, bw, bh)?);
        self.cache_put(
            key,
            CachedArt {
                raster: art.clone(),
                wipe: None,
                words: None,
            },
        );
        Some(art)
    }

    /// Logotipo superior limpio, sin máscaras ni marcos.
    fn build_editorial_logo(&self, image: &Raster, region: Pixels) -> Option<(Raster, Pixels)> {
        self.build_logo_at(image, region, None)
    }

    /// Compone el logo al tamaño que corresponde a su región y lo centra.
    ///
    /// El `center` explícito lo usa el arrastre para previsualizar sin tocar
    /// los parámetros. El escalado baja con filtro bicúbico: con
    /// `draw_centered` el filtro por defecto de `tiny-skia` es el vecino más
    /// cercano y el logo grande se veía en bloques.
    fn build_logo_at(
        &self,
        image: &Raster,
        region: Pixels,
        center: Option<(f32, f32)>,
    ) -> Option<(Raster, Pixels)> {
        let factor = self.editorial.logo_scale.clamp(0.5, 1.4);
        let scale =
            (region.w / image.width() as f32).min(region.h / image.height() as f32) * factor;
        if scale <= 0.0 {
            return None;
        }
        let width = (image.width() as f32 * scale).round().max(1.0) as u32;
        let height = (image.height() as f32 * scale).round().max(1.0) as u32;
        let art = image.resized(width, height);
        let frame_w = self.spec.width as f32;
        let frame_h = self.spec.height as f32;
        let half_w = width as f32 / 2.0;
        let half_h = height as f32 / 2.0;
        let (nx, ny) = center.unwrap_or((self.editorial.logo_x, self.editorial.logo_y));
        let center_x = (nx.clamp(0.0, 1.0) * frame_w).clamp(half_w, (frame_w - half_w).max(half_w));
        let center_y = (ny.clamp(0.0, 1.0) * frame_h).clamp(half_h, (frame_h - half_h).max(half_h));
        let rect = Pixels {
            x: center_x - half_w,
            y: center_y - half_h,
            w: width as f32,
            h: height as f32,
        };
        Some((art, rect))
    }

    fn build_editorial_artist(&self, meta: &Meta, region: Pixels) -> Option<(Raster, Pixels)> {
        let text = self
            .editorial
            .photo_text
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .or_else(|| clean(&meta.artist))?;
        let text = if self.glossy {
            text.to_string()
        } else {
            text.to_uppercase()
        };
        let height = self.spec.height as f32;
        let size = (height * 0.030).clamp(16.0, 44.0) * self.group_scale();
        let default_color = if self.glossy {
            self.editorial.glossy_accent()
        } else if self.backdrop == BackdropMode::Editorial {
            self.editorial.ink_on_support()
        } else {
            "#F4EFE2".to_string()
        };
        let panel = self.editorial_panel();
        let max_w = (panel.w - region.x * 2.0).max(region.w);
        let color = self
            .editorial
            .photo_text_color
            .as_deref()
            .and_then(normalize_hex)
            .unwrap_or(default_color);
        let art = self.editorial_text_art(&text, size, 900, &color, max_w)?;
        let horizontal = self.spec.width >= self.spec.height;
        let x = region.x + self.editorial.photo_text_offset_x.clamp(-1.0, 1.0) * region.w;
        let base_y = if self.glossy {
            (region.y + region.h - art.height() as f32 - height * 0.012).max(height * 0.015)
        } else if horizontal {
            (region.y - art.height() as f32 - height * 0.012).max(height * 0.015)
        } else {
            (panel.h - art.height() as f32 - height * 0.008).max(height * 0.01)
        };
        let y = base_y + self.editorial.photo_text_offset_y.clamp(-1.0, 1.0) * region.h;
        let rect = self.meta_rect(Pixels {
            x,
            y,
            w: art.width() as f32,
            h: art.height() as f32,
        });
        Some((art, rect))
    }

    /// Imagen editorial limpia: se ajusta a la región sin cambiar su forma.
    fn build_editorial_badge_from(
        &self,
        image: &Raster,
        region: Pixels,
    ) -> Option<(Raster, Pixels)> {
        let factor = self.editorial.cover_scale.clamp(0.6, 1.4);
        let scale =
            (region.w / image.width() as f32).min(region.h / image.height() as f32) * factor;
        if scale <= 0.0 {
            return None;
        }
        let width = (image.width() as f32 * scale).round().max(1.0) as u32;
        let height = (image.height() as f32 * scale).round().max(1.0) as u32;
        let mut out = Raster::new(width, height);
        out.draw_centered(image, width as f32 / 2.0, height as f32 / 2.0, scale, 1.0);
        let frame_w = self.spec.width as f32;
        let frame_h = self.spec.height as f32;
        let half_w = width as f32 / 2.0;
        let half_h = height as f32 / 2.0;
        let center_x = (self.editorial.cover_x.clamp(0.0, 1.0) * frame_w)
            .clamp(half_w, (frame_w - half_w).max(half_w));
        let center_y = (self.editorial.cover_y.clamp(0.0, 1.0) * frame_h)
            .clamp(half_h, (frame_h - half_h).max(half_h));
        let rect = Pixels {
            x: center_x - half_w,
            y: center_y - half_h,
            w: width as f32,
            h: height as f32,
        };
        Some((out, rect))
    }

    /// Fila horizontal de metadatos de la familia Editorial.
    fn build_editorial_ficha(&self, meta: &Meta, region: Pixels) -> Option<Raster> {
        let items = editorial_metadata(meta, self.ficha_level);
        if items.is_empty() {
            return None;
        }
        let color = self.editorial.ink_on_background();
        let accent = self.editorial.accent_rgba();
        let base_size = (region.h * 0.52).clamp(8.0, 24.0 * self.group_scale());
        let mut arts: Vec<Raster> = items
            .iter()
            .filter_map(|(item, weight, index, field)| {
                let size = (base_size * self.editorial.meta_scales[*index].clamp(0.6, 1.6))
                    .clamp(6.0, 40.0);
                let color = self.meta_color(*field, &color);
                self.editorial_text_art(item, size, *weight, &color, region.w * 0.9)
            })
            .collect();
        if arts.is_empty() {
            return None;
        }
        let gap = (base_size * 1.1).max(8.0);
        let original: f32 = arts.iter().map(|art| art.width() as f32).sum::<f32>()
            + gap * (arts.len() as f32 - 1.0);
        let scale = (region.w / original).min(1.0);
        if scale < 1.0 {
            for art in &mut arts {
                let w = (art.width() as f32 * scale).round().max(1.0) as u32;
                let h = (art.height() as f32 * scale).round().max(1.0) as u32;
                *art = art.resized(w, h);
            }
        }
        let sum: f32 = arts.iter().map(|art| art.width() as f32).sum();
        let gap = if arts.len() > 1 {
            (region.w - sum) / (arts.len() as f32 - 1.0)
        } else {
            0.0
        };
        let start = if arts.len() > 1 {
            0.0
        } else {
            (region.w - sum) / 2.0
        };
        let mut out = Raster::new(region.w.max(1.0) as u32, region.h.max(1.0) as u32);
        let dot = (base_size * 0.14).max(2.0);
        let mut x = start;
        for (index, art) in arts.iter().enumerate() {
            let y = (region.h - art.height() as f32) / 2.0;
            out.draw(art, x as i32, y as i32, 1.0);
            x += art.width() as f32;
            if index + 1 < arts.len() {
                out.fill_rect(
                    x + gap / 2.0 - dot / 2.0,
                    region.h / 2.0 - dot / 2.0,
                    dot,
                    dot,
                    accent,
                );
                x += gap;
            }
        }
        Some(out)
    }

    fn build_ambient_board(&self, bytes: &[u8]) -> Option<Raster> {
        let mut bg = Raster::blurred_cover(bytes, self.spec.width, self.spec.height, 14.0).ok()?;
        bg.fill_rect(
            0.0,
            0.0,
            self.spec.width as f32,
            self.spec.height as f32,
            [0x10, 0x10, 0x10, 105],
        );
        if let Ok(fg) = rasterize_sized(
            &self.fonts,
            &self.board_svg,
            self.spec.width,
            self.spec.height,
        ) {
            bg.draw(&fg, 0, 0, 1.0);
        }
        Some(bg)
    }

    /// Fondo mínimo de emergencia.
    fn fallback_board(&self) -> Raster {
        let mut board = Raster::new(self.spec.width, self.spec.height);
        board.fill(BG);

        let (w, h) = (self.spec.width as f32, self.spec.height as f32);
        let mx = w * 0.06;
        let my = h * 0.08;
        board.fill_rect(mx, my, w - mx * 2.0, h - my * 2.0, BOARD);

        let t = 7.0;
        board.fill_rect(mx, my, w - mx * 2.0, t, LIME);
        board.fill_rect(mx, h - my - t, w - mx * 2.0, t, LIME);
        board.fill_rect(mx, my, t, h - my * 2.0, LIME);
        board.fill_rect(w - mx - t, my, t, h - my * 2.0, LIME);
        board
    }

    /// Rasteriza un asset al rectángulo de su región.
    fn region_asset(&self, svg: &str, rect: Pixels) -> Option<(Raster, Pixels)> {
        let art = rasterize_sized(
            &self.fonts,
            svg,
            rect.w.round().max(1.0) as u32,
            rect.h.round().max(1.0) as u32,
        )
        .ok()?;
        Some((art, rect))
    }

    /// Etiqueta LETRA: se ancla arriba de la región de letra.
    fn build_sticker(&self, skin: &Skin) -> Option<(Raster, Pixels)> {
        let svg = skin.sticker_svg.as_deref()?;
        let w = (self.spec.width as f32 * 0.135).max(96.0);
        let h = w * 120.0 / 460.0;
        let rect = Pixels {
            x: self.lyric.x,
            y: (self.lyric.y - h - self.spec.height as f32 * 0.012).max(0.0),
            w,
            h,
        };
        self.region_asset(svg, rect)
    }

    /// Logo de marca en la esquina, alineado a la derecha de su región.
    fn build_wordmark(&self, base: &Raster, rect: Pixels) -> Option<(Raster, Pixels)> {
        // El logo se ajusta a su región: si la plantilla declara un hueco chico,
        // el logo no lo desborda. Así una plantilla nueva no puede romper el cuadro.
        let ratio = base.width() as f32 / base.height() as f32;
        let mut h = (self.spec.height as f32 * 0.115).min(rect.h).max(24.0);
        let mut w = h * ratio;
        if w > rect.w {
            w = rect.w.max(24.0);
            h = w / ratio;
        }

        let art = base.resized(w.round() as u32, h.round() as u32);
        let x = rect.x + rect.w - art.width() as f32;
        let y = rect.y;
        if std::env::var_os("KUMBIA_DEBUG").is_some() {
            eprintln!(
                "wordmark: region x={:.1} y={:.1} w={:.1} h={:.1} → arte {}x{} en ({:.1}, {:.1})",
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                art.width(),
                art.height(),
                x,
                y
            );
        }
        Some((art, Pixels { x, y, w, h }))
    }

    /// Logo grande que entra en el cierre.
    /// Compone una sola vez la pantalla final completa.
    fn build_end_screen(&self) -> Raster {
        if self.end_screen.kind == EndScreenKind::Tiktok {
            return self.build_tiktok_end_screen();
        }
        let w = self.spec.width as f32;
        let h = self.spec.height as f32;
        let vertical = h > w;
        let bg = parse_hex_color(&self.end_screen.background).unwrap_or([16, 16, 16]);
        let text = parse_hex_color(&self.end_screen.text).unwrap_or([244, 239, 226]);
        let accent = parse_hex_color(&self.end_screen.accent).unwrap_or([198, 242, 75]);
        let text_hex = rgb_hex(text);
        let accent_hex = rgb_hex(accent);
        let mut out = Raster::new(self.spec.width.max(1), self.spec.height.max(1));
        out.fill([bg[0], bg[1], bg[2], 255]);

        let logo_w = if vertical { w * 0.56 } else { w * 0.30 };
        let mut top = h * 0.14;
        if self.end_screen.show_logo {
            if let Some(logo) = self.end_logo_base.as_deref() {
                let scale = logo_w / logo.width() as f32;
                let lh = logo.height() as f32 * scale;
                let (cx, cy) = if vertical {
                    (w / 2.0, top + lh / 2.0)
                } else {
                    (w / 2.0, h * 0.35)
                };
                out.draw_centered(logo, cx, cy, scale, 1.0);
                if vertical {
                    top = cy + lh / 2.0 + h * 0.08;
                }
            }
        }

        // En horizontal solo quedan el logo y la animación de suscripción.
        // El mensaje, la llamada y las zonas se reservan al cierre vertical.
        if !vertical {
            return out;
        }

        let max_w = w * 0.82;
        let title_size = h * 0.045;
        let mut cursor = (top + h * 0.04).max(h * 0.30);
        let centered = |art: &Raster| (w - art.width() as f32) / 2.0;

        if self.end_screen.show_message {
            let max_chars = (max_w / (title_size * 0.54)).max(12.0) as usize;
            for line in wrap_end_text(&self.end_screen.message, max_chars) {
                if let Some(art) = self.editorial_text_art(&line, title_size, 800, &text_hex, max_w)
                {
                    let x = centered(&art);
                    out.draw(&art, x as i32, cursor as i32, 1.0);
                    cursor += art.height() as f32 + title_size * 0.18;
                }
            }
            cursor += title_size * 0.22;
        }

        if self.end_screen.show_cta && !self.end_screen.cta.trim().is_empty() {
            let size = title_size * 0.55;
            if let Some(art) =
                self.editorial_text_art(self.end_screen.cta.trim(), size, 600, &accent_hex, max_w)
            {
                let x = centered(&art);
                out.draw(&art, x as i32, cursor as i32, 1.0);
                cursor += art.height() as f32 + size * 0.30;
            }
        }

        let bar_w = w * 0.22;
        out.fill_rect(
            (w - bar_w) / 2.0,
            cursor.max(h * 0.88),
            bar_w,
            (h * 0.0035).max(2.0),
            [accent[0], accent[1], accent[2], 255],
        );

        out
    }

    fn build_tiktok_end_screen(&self) -> Raster {
        let w = self.spec.width as f32;
        let h = self.spec.height as f32;
        let bg = parse_hex_color(&self.end_screen.background).unwrap_or([7, 7, 7]);
        let text = parse_hex_color(&self.end_screen.text).unwrap_or([247, 242, 232]);
        let accent = parse_hex_color(&self.end_screen.accent).unwrap_or([41, 215, 232]);
        let text_hex = rgb_hex(text);
        let accent_hex = rgb_hex(accent);
        let mut out = Raster::new(self.spec.width.max(1), self.spec.height.max(1));
        out.fill([bg[0], bg[1], bg[2], 255]);

        if self.end_screen.show_logo {
            if let Some(logo) = self.end_logo_base.as_deref() {
                let logo_w = w * 0.40;
                let scale = logo_w / logo.width() as f32;
                out.draw_centered(logo, w / 2.0, h * 0.25, scale, 1.0);
            }
        }

        if self.end_screen.show_message {
            if let Some(art) = self.editorial_text_art(
                self.end_screen.message.trim(),
                h * 0.060,
                900,
                &text_hex,
                w * 0.82,
            ) {
                let x = (w - art.width() as f32) / 2.0;
                out.draw(&art, x as i32, (h * 0.43) as i32, 1.0);
            }
        }

        if self.end_screen.show_cta {
            let bar_w = w * 0.40;
            let bar_h = (h * 0.006).max(4.0);
            out.fill_rect(
                (w - bar_w) / 2.0,
                h * 0.535,
                bar_w,
                bar_h,
                [accent[0], accent[1], accent[2], 255],
            );
            if let Some(art) = self.editorial_text_art(
                self.end_screen.cta.trim(),
                h * 0.032,
                700,
                &accent_hex,
                w * 0.82,
            ) {
                let x = (w - art.width() as f32) / 2.0;
                out.draw(&art, x as i32, (h * 0.59) as i32, 1.0);
            }
        }
        out
    }

    fn build_outro_wordmark(&self, base: &Raster) -> Option<Raster> {
        let w = (self.lyric.w * 0.52).round().max(64.0);
        let h = (w * base.height() as f32 / base.width() as f32)
            .round()
            .max(64.0);
        Some(base.resized(w as u32, h as u32))
    }

    fn active_size(&self) -> f32 {
        let base = (self.spec.height as f32 * 0.115).min(self.lyric.h * 0.25);
        let scale = self.lyric_layout.scale.clamp(0.6, 1.6);
        // El bloque activo no puede crecer más allá de la región: la letra
        // nunca debe invadir la ficha ni la barra.
        (base * scale).min(self.lyric.h * 0.30)
    }

    /// Posición horizontal de una línea según la alineación elegida.
    fn lyric_x(&self, art_w: f32) -> i32 {
        let x = match self.lyric_layout.align {
            TextAlign::Left => self.lyric.x,
            TextAlign::Center => self.lyric.x + (self.lyric.w - art_w) / 2.0,
            TextAlign::Right => self.lyric.x + self.lyric.w - art_w,
        };
        x as i32
    }

    /// Inserta en la caché desalojando las entradas más viejas hasta entrar
    /// en el presupuesto. Un miss solo re-rasteriza: desalojar es invisible.
    fn cache_put(&mut self, key: String, entry: CachedArt) {
        const MAX_CACHE_BYTES: usize = 128 * 1024 * 1024;
        fn bytes_of(raster: &Raster) -> usize {
            raster.width() as usize * raster.height() as usize * 4
        }
        let bytes = bytes_of(&entry.raster);
        if bytes > MAX_CACHE_BYTES {
            return;
        }
        if let Some(previous) = self.cache.insert(key.clone(), entry) {
            self.cache_bytes -= bytes_of(&previous.raster);
        }
        if let Some(pos) = self.cache_order.iter().position(|k| k == &key) {
            self.cache_order.remove(pos);
        }
        self.cache_order.push_back(key.clone());
        self.cache_bytes += bytes;
        while self.cache_bytes > MAX_CACHE_BYTES {
            let Some(oldest) = self.cache_order.pop_front() else {
                break;
            };
            if let Some(evicted) = self.cache.remove(&oldest) {
                self.cache_bytes -= bytes_of(&evicted.raster);
            }
        }
    }

    /// Techo del bloque anterior; el aire crece o se encoge con `lyric_gap`.
    fn prev_top(&self) -> f32 {
        let offset = (0.12 - (self.lyric_layout.gap - 1.0) * 0.04).clamp(0.03, 0.24);
        self.lyric.y + self.lyric.h * offset
    }

    /// Base del bloque siguiente; el aire crece o se encoge con `lyric_gap`.
    fn next_base(&self) -> f32 {
        let offset = (0.66 + (self.lyric_layout.gap - 1.0) * 0.06).clamp(0.55, 0.86);
        self.lyric.y + self.lyric.h * offset
    }

    /// Verso anterior al activo, para dejarlo de contexto arriba.
    ///
    /// Hay que retroceder **más** que la anticipación visual: si se consulta
    /// `start - 1`, `active_at` todavía encuentra el verso que empieza en
    /// `start` por los 150 ms de anticipación y se dibuja la línea activa dos
    /// veces.
    fn previous_of(&self, cue: &Cue) -> Option<Cue> {
        let start = cue.start_ms?;
        let before = start - LyricDoc::ANTICIPATION_MS - 1;
        self.doc.active_at(before).cloned()
    }

    /// Rasteriza la nota una sola vez.
    fn render_note(&self, skin: &Skin) -> Option<Raster> {
        let svg = skin.note_svg.as_deref()?;
        rasterize(&self.fonts, svg).ok()
    }

    /// Trazo de pincel del ancho de una línea, cacheado por ancho.
    fn underline_art(&mut self, width: u32, size: f32) -> Option<Arc<Raster>> {
        let height = (size * 0.14).round().max(5.0) as u32;
        let key = format!("u|{width}|{height}");
        if !self.cache.contains_key(&key) {
            let svg = underline_svg(width, height);
            let art = Arc::new(rasterize(&self.fonts, &svg).ok()?);
            self.cache_put(
                key.clone(),
                CachedArt {
                    raster: art,
                    wipe: None,
                    words: None,
                },
            );
        }
        self.cache.get(&key).map(|entry| entry.raster.clone())
    }

    fn line_art(&mut self, text: &str, variant: Variant, size: f32) -> Option<LineArt> {
        let key = format!(
            "{}|{}|{}|{}|{}",
            match variant {
                Variant::Active => "a",
                Variant::Next => "n",
            },
            self.lyric_font.family,
            self.lyric_font.weight,
            size.round() as i32,
            text
        );
        if !self.cache.contains_key(&key) {
            let raster = Arc::new(self.render_line(text, variant, size)?);
            // El corte del barrido se calcula una vez, al rasterizar: antes
            // `draw_wipe_line` re-escaneaba el arte completo por fotograma.
            let wipe = if matches!(variant, Variant::Active) {
                row_split(&raster).map(|split| {
                    let share = kumbia_core::lyrics::split_line(text)
                        .map(|(first, second)| {
                            let first = first.chars().count();
                            let total = first + second.chars().count();
                            if total == 0 {
                                0.5
                            } else {
                                first as f32 / total as f32
                            }
                        })
                        .unwrap_or(0.5)
                        .clamp(0.05, 0.95);
                    (split, share)
                })
            } else {
                None
            };
            let words = if matches!(variant, Variant::Active) {
                word_boxes(&raster, text).map(Arc::new)
            } else {
                None
            };
            self.cache_put(
                key.clone(),
                CachedArt {
                    raster,
                    wipe,
                    words,
                },
            );
        }
        self.cache.get(&key).map(|entry| LineArt {
            raster: entry.raster.clone(),
            wipe: entry.wipe,
            words: entry.words.clone(),
        })
    }

    fn render_line(&self, text: &str, variant: Variant, size: f32) -> Option<Raster> {
        let editorial = self.backdrop == BackdropMode::Editorial;
        let mut color = self.lyric_layout.color.as_deref().and_then(normalize_hex);
        if color.is_none() && editorial {
            color = Some(self.editorial.accent_hex());
        }
        let next_color = self
            .lyric_layout
            .next_color
            .as_deref()
            .and_then(normalize_hex);
        let ink = editorial.then(|| self.editorial.ink_on_background());
        let requested_weight = self.lyric_layout.weight.numeric(self.lyric_font.weight);
        let has_face = self.lyric_font.weights.contains(&requested_weight);
        // En una familia con varias caras, un peso que no existe se resuelve
        // con la cara más cercana. El refuerzo faux queda para las familias de
        // una sola cara, donde no hay otra forma de cambiar el grosor.
        let weight = if has_face || self.lyric_font.weights.len() <= 1 {
            requested_weight
        } else {
            self.lyric_font
                .weights
                .iter()
                .copied()
                .min_by_key(|w| (*w as i32 - requested_weight as i32).abs())
                .unwrap_or(requested_weight)
        };
        let style = LineStyle {
            look: &self.look,
            family: &self.lyric_font.family,
            weight,
            faux: if has_face || self.lyric_font.weights.len() > 1 {
                0.0
            } else {
                self.lyric_layout.weight.faux()
            },
            color: color.as_deref(),
            next_color: next_color.as_deref(),
            align: self.lyric_layout.align,
            line_height: self.lyric_layout.line_height.clamp(0.8, 1.4),
            tracking: self.lyric_layout.tracking.clamp(-6.0, 6.0),
            ink,
            stroke_scale: if matches!(self.look.style, LyricStyle::Solid) {
                0.0
            } else if editorial {
                0.22
            } else {
                1.0
            },
            // Presentación limpia: sin inclinación de línea.
            rotation: 0.0,
        };
        let svg = line_svg(text, size, variant, &style);
        let first = match rasterize(&self.fonts, &svg) {
            Ok(r) => r,
            Err(_) => {
                // Una estrofa entera puede evaporarse del video si esto se
                // calla: la línea jamás entra a la caché y no se dibuja nunca.
                self.warn(&format!("una línea de letra no se pudo dibujar: «{text}»"));
                return None;
            }
        };
        let (_, _, w, h) = first.ink_bbox()?;

        let max_w = self.lyric.w;
        let max_h = self.lyric.h * 0.60;
        // El ajuste respeta las dos dimensiones: crecer el tamaño a mano no
        // puede empujar la letra fuera de su región.
        let scale = (max_w / w as f32).min(max_h / h as f32).min(1.0);

        // Si para entrar hay que encogerla mucho, se parte en dos renglones.
        // Así la letra se queda grande en vez de volverse un subtítulo.
        if scale < 0.78 {
            if let Some((first, second)) = kumbia_core::lyrics::split_line(text) {
                let wrapped = line_svg_wrapped(&first, &second, size * 0.96, variant, &style);
                let art = self.fit_art_with(&wrapped, max_w, Some(max_h));
                if art.is_none() {
                    self.warn(&format!("una línea de letra no se pudo dibujar: «{text}»"));
                }
                return art;
            }
        }

        let full = if (scale - 1.0).abs() > f32::EPSILON {
            rasterize_scaled(&self.fonts, &svg, scale).ok()?
        } else {
            first
        };

        let (bx, by, bw, bh) = full.ink_bbox()?;
        full.crop(bx as i32, by as i32, bw, bh)
    }
}

/// Escala de una imagen para cubrir o contener una región.
fn artwork_scale(image_w: f32, image_h: f32, region_w: f32, region_h: f32, fit: ArtworkFit) -> f32 {
    if image_w <= 0.0 || image_h <= 0.0 {
        return 1.0;
    }
    let x = region_w / image_w;
    let y = region_h / image_h;
    match fit {
        ArtworkFit::Cover => x.max(y),
        ArtworkFit::Contain => x.min(y),
    }
}

pub(super) fn escape_xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Arma las líneas de la ficha omitiendo lo que no existe.
///
/// Nunca deja un rótulo vacío: si no queda nada, devuelve una lista vacía y la
/// plantilla no dibuja la ficha.
/// Paletas manuales del fondo degradado.
fn editorial_metadata(meta: &Meta, level: FichaLevel) -> Vec<(String, u16, usize, MetaField)> {
    if level == FichaLevel::Hidden {
        return Vec::new();
    }
    let mut items = Vec::new();
    if level == FichaLevel::Full {
        if let Some(album) = clean(&meta.album) {
            items.push((album.to_uppercase(), 600, 0, MetaField::Album));
        }
        if let Some(label) = clean(&meta.label) {
            items.push((label.to_uppercase(), 500, 1, MetaField::Label));
        }
    }
    if let Some(year) = meta.year {
        items.push((year.to_string(), 500, 2, MetaField::Year));
    }
    if let Some(artist) = clean(&meta.artist) {
        let artist = artist.to_uppercase();
        items.retain(|(item, _, _, _)| !item.eq_ignore_ascii_case(&artist));
    }
    items
}

fn ficha_rows(meta: &Meta, level: FichaLevel) -> Vec<FichaRow> {
    if level == FichaLevel::Hidden {
        return Vec::new();
    }

    let mut rows: Vec<FichaRow> = Vec::new();

    // Jerarquía: artista y título mandan; el resto acompaña.
    if let Some(artist) = clean(&meta.artist) {
        rows.push(FichaRow {
            segments: vec![FichaSegment {
                text: artist.to_uppercase(),
                color: "#C6F24B",
                field: MetaField::Artist,
            }],
            kind: FichaRowKind::Artist,
        });
    }
    if let Some(title) = clean(&meta.title) {
        rows.push(FichaRow {
            segments: vec![FichaSegment {
                text: title.to_uppercase(),
                color: "#F4EFE2",
                field: MetaField::Title,
            }],
            kind: FichaRowKind::Title,
        });
    }

    if level == FichaLevel::Full {
        if let Some(album) = clean(&meta.album) {
            rows.push(FichaRow {
                segments: vec![FichaSegment {
                    text: album.to_uppercase(),
                    color: "#B8B2A4",
                    field: MetaField::Album,
                }],
                kind: FichaRowKind::Album,
            });
        }

        let mut bottom = Vec::new();
        if let Some(label) = clean(&meta.label) {
            bottom.push(FichaSegment {
                text: label.to_string(),
                color: "#7E7A72",
                field: MetaField::Label,
            });
        }
        if let Some(year) = meta.year {
            bottom.push(FichaSegment {
                text: year.to_string(),
                color: "#7E7A72",
                field: MetaField::Year,
            });
        }
        if !bottom.is_empty() {
            rows.push(FichaRow {
                segments: bottom,
                kind: FichaRowKind::Details,
            });
        }
    }

    rows
}

/// Texto limpio de un campo opcional, o `None` si está vacío.
fn clean(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

/// Segmento que contiene `t` (sin huecos): el tema que suena ahora.
fn rb_current_segment(segments: &[RockolaSegmentView], t_ms: i64) -> Option<usize> {
    segments
        .iter()
        .position(|s| s.start_ms <= t_ms && t_ms < s.end_ms)
}

/// Segmento a exhibir en `t`: el actual o, en un hueco, el último que empezó.
fn rb_display_segment(segments: &[RockolaSegmentView], t_ms: i64) -> usize {
    if segments.is_empty() {
        return 0;
    }
    rb_current_segment(segments, t_ms)
        .or_else(|| segments.iter().rposition(|s| s.start_ms <= t_ms))
        .unwrap_or(0)
}

/// Cue de foto en `t`: el que lo contiene o, en un hueco, el último que terminó.
fn rb_cue_at(cues: &[RockolaCueView], t_ms: i64) -> Option<usize> {
    cues.iter()
        .position(|c| c.start_ms <= t_ms && t_ms < c.end_ms)
        .or_else(|| cues.iter().rposition(|c| c.start_ms <= t_ms))
}

/// Clave de la fuente de foto vigente en `t`: cue (0) o segmento fallback (1).
fn rb_source_key(
    segments: &[RockolaSegmentView],
    cues: &[RockolaCueView],
    t_ms: i64,
) -> (u8, usize) {
    match rb_cue_at(cues, t_ms) {
        Some(i) => (0, i),
        None => (1, rb_display_segment(segments, t_ms)),
    }
}

/// Barra del reproductor de rockola: fondo, botón central y anterior/siguiente.
fn rockola_player_static(region: Pixels) -> Arc<Raster> {
    let mut art = Raster::new(region.w as u32, region.h as u32);
    art.fill([8, 22, 30, 255]);
    art.fill_rect(0.0, 0.0, region.w, 4.0, [51, 66, 77, 255]);
    let cx = region.w / 2.0;
    let cy = region.h / 2.0;
    let ring_r = region.h * 0.34;
    // Aro del botón de pausa, píxel a píxel (sin TTF de glifos).
    let (w_px, h_px) = (art.width(), art.height());
    let data = art.pixmap.data_mut();
    for yy in 0..h_px {
        for xx in 0..w_px {
            let dx = xx as f32 + 0.5 - cx;
            let dy = yy as f32 + 0.5 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if d >= ring_r - 2.0 && d <= ring_r + 2.0 {
                let at = ((yy * w_px + xx) * 4) as usize;
                data[at] = 235;
                data[at + 1] = 242;
                data[at + 2] = 248;
                data[at + 3] = 255;
            }
        }
    }
    let ink = [235, 242, 248, 255];
    art.fill_rect(cx - 11.0, cy - 13.0, 7.0, 26.0, ink);
    art.fill_rect(cx + 4.0, cy - 13.0, 7.0, 26.0, ink);
    // Anterior / siguiente: triángulos por filas, fuera del aro.
    for dy in -13i32..=13 {
        let expand = dy.abs() as f32 * (24.0 / 13.0);
        let left_x = cx - 82.0 + expand;
        art.fill_rect(left_x, cy + dy as f32, (cx - 58.0) - left_x, 1.0, ink);
        let right_end = cx + 58.0 + expand;
        art.fill_rect(cx + 58.0, cy + dy as f32, right_end - (cx + 58.0), 1.0, ink);
    }
    art.fill_rect(cx - 88.0, cy - 13.0, 5.0, 26.0, ink);
    art.fill_rect(cx + 83.0, cy - 13.0, 5.0, 26.0, ink);
    Arc::new(art)
}

/// Reparto vertical del índice de la plantilla de perfil: filas compactas
/// arriba, con cabecera algo más alta y títulos algo más grandes que R-B.
fn rp_index_layout(region: Pixels, n: usize) -> (f32, f32, f32, f32) {
    let header_h = (region.h * 0.07).clamp(24.0, 36.0);
    let pitch_avail = ((region.h - header_h) / n.max(1) as f32).max(8.0);
    let title = (pitch_avail * 0.50).clamp(13.0, 30.0);
    let pitch = pitch_avail.min(title * 2.15).max(title * 1.35);
    (header_h, pitch, title, title * 0.66)
}

/// Cuadrícula del mosaico del perfil: mismas columnas que R-B, con aire más
/// generoso entre portadas como en la referencia.
fn rp_grid_layout(region: Pixels, n: usize) -> (usize, f32, f32, f32) {
    let n = n.max(1);
    let cols = if n <= 3 {
        n
    } else if n <= 6 {
        3
    } else if n <= 12 {
        4
    } else {
        5
    };
    let rows = n.div_ceil(cols);
    let gap = (region.w * 0.038).clamp(14.0, 34.0);
    let slot_h = ((region.h - (rows - 1) as f32 * gap) / rows as f32).max(24.0);
    let tile_by_w = ((region.w - (cols - 1) as f32 * gap) / cols as f32).max(16.0);
    let tile = tile_by_w.min(slot_h / 1.3).max(16.0);
    (cols, tile, tile * 0.30, gap)
}

/// Reparto vertical del índice: (cabecera, paso de fila, tamaño título, tamaño artista).
fn rb_index_layout(region: Pixels, n: usize) -> (f32, f32, f32, f32) {
    let header_h = (region.h * 0.075).clamp(20.0, 36.0);
    let pitch_avail = ((region.h - header_h) / n.max(1) as f32).max(8.0);
    let title = (pitch_avail * 0.52).clamp(12.0, 27.0);
    // Con pocos temas el paso no se estira: las filas quedan agrupadas arriba
    // como en la referencia, no separadas por huecos vacíos.
    let pitch = pitch_avail.min(title * 1.9).max(title * 1.2);
    (header_h, pitch, title, title * 0.66)
}

/// Cuadrícula del mosaico: (columnas, lado del tile, alto de rótulos). El tile
/// aprovecha el menor de ancho/alto disponible para que todos los álbumes
/// únicos quepan sin scroll.
fn rb_grid_layout(region: Pixels, n: usize) -> (usize, f32, f32) {
    let n = n.max(1);
    let cols = if n <= 3 {
        n
    } else if n <= 6 {
        3
    } else if n <= 12 {
        4
    } else {
        5
    };
    let rows = n.div_ceil(cols);
    let gap = 12.0;
    let slot_h = ((region.h - (rows - 1) as f32 * gap) / rows as f32).max(24.0);
    let tile_by_w = ((region.w - (cols - 1) as f32 * gap) / cols as f32).max(16.0);
    let tile = tile_by_w.min(slot_h / 1.3).max(16.0);
    (cols, tile, tile * 0.3)
}

/// Copia en escala de grises de un raster (para portadas inactivas).
fn to_grayscale(art: &Raster) -> Raster {
    let mut copy = art.clone();
    for px in copy.pixmap.data_mut().chunks_exact_mut(4) {
        let lum = (px[0] as u32 * 2126 + px[1] as u32 * 7152 + px[2] as u32 * 722) / 10000;
        px[0] = lum as u8;
        px[1] = lum as u8;
        px[2] = lum as u8;
    }
    copy
}

/// Métricas del panel central editorial: (título, metadatos, tema en curso,
/// alto de la cabecera).
fn ed_center_metrics(region: Pixels) -> (f32, f32, f32, f32) {
    let title = (region.h * 0.095).clamp(30.0, 72.0);
    let meta = (region.h * 0.038).clamp(14.0, 24.0);
    let now = (region.h * 0.034).clamp(13.0, 22.0);
    let meta_y = title * 1.15;
    let now_y = meta_y + meta * 1.75;
    let header = now_y + now * 1.9 + 10.0;
    (title, meta, now, header)
}

/// Métricas del listado derecho editorial: alto de fila y tamaños de texto.
fn ed_index_metrics(region: Pixels) -> (f32, f32, f32) {
    let row_h = (region.w * 0.125).clamp(34.0, 66.0);
    let title = (row_h * 0.40).clamp(13.0, 26.0);
    let number = (title * 0.82).clamp(11.0, 19.0);
    (row_h, title, number)
}

/// Reparto de la pasarela: hasta siete portadas uniformes por pantalla. Con
/// pocos álbumes las portadas aprovechan el ancho sin deformarse; con más de
/// siete se usa una ventana de siete y el resto entra por desplazamiento.
fn ed_carousel_layout(region: Pixels, count: usize) -> (usize, f32, f32) {
    let slots = count.clamp(1, 7);
    let gap = (region.w * 0.012).clamp(10.0, 26.0);
    let tile_by_w = ((region.w - gap * (slots - 1) as f32) / slots as f32).max(24.0);
    let tile = tile_by_w.min(region.h * 0.86).max(24.0);
    (slots, tile, gap)
}

/// Texto de álbum: "2018 · 13 canciones · 58 min" con lo que exista.
fn ed_album_meta(year: Option<i32>, tracks: u32, total_ms: i64) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(year) = year {
        parts.push(year.to_string());
    }
    if tracks > 0 {
        parts.push(if tracks == 1 {
            "1 canción".to_string()
        } else {
            format!("{tracks} canciones")
        });
    }
    if total_ms > 0 {
        let mins = ((total_ms + 30_000) / 60_000).max(1);
        if mins >= 60 {
            parts.push(format!("{} h {:02} min", mins / 60, mins % 60));
        } else {
            parts.push(format!("{mins} min"));
        }
    }
    parts.join(" · ")
}

fn wrap_ed_line(line: &str, max_chars: usize) -> Vec<String> {
    let max_chars = max_chars.max(6);
    let mut out = Vec::new();
    let mut current = String::new();
    for word in line.split_whitespace() {
        if word.chars().count() > max_chars {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            let mut chunk = String::new();
            for ch in word.chars() {
                chunk.push(ch);
                if chunk.chars().count() >= max_chars {
                    out.push(std::mem::take(&mut chunk));
                }
            }
            current = chunk;
            continue;
        }
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if candidate.chars().count() <= max_chars {
            current = candidate;
        } else {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            current = word.to_string();
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// Dibuja un raster recortado a la ventana vertical `[clip_top, clip_bottom)`
/// (píxeles de lienzo). Evita que las filas del listado invadan otros paneles
/// cuando la lista se desplaza.
#[allow(clippy::too_many_arguments)]
fn draw_clipped_vertical(
    canvas: &mut Raster,
    src: &Raster,
    x: i32,
    y: i32,
    opacity: f32,
    clip_top: f32,
    clip_bottom: f32,
) {
    let top = (y as f32).max(clip_top);
    let bottom = (y as f32 + src.height() as f32).min(clip_bottom);
    if bottom <= top {
        return;
    }
    let src_y = (top - y as f32).floor().max(0.0) as u32;
    if src_y >= src.height() {
        return;
    }
    let src_h = ((bottom - top).floor().max(1.0) as u32).min(src.height() - src_y);
    if let Some(part) = src.crop(0, src_y as i32, src.width(), src_h) {
        canvas.draw(&part, x, top as i32, opacity);
    }
}

/// Igual que [`draw_clipped_vertical`], recortando también en horizontal.
#[allow(clippy::too_many_arguments)]
fn draw_clipped_rect(
    canvas: &mut Raster,
    src: &Raster,
    x: f32,
    y: f32,
    opacity: f32,
    clip: (f32, f32, f32, f32),
) {
    let (cx0, cy0, cx1, cy1) = clip;
    let left = x.max(cx0);
    let top = y.max(cy0);
    let right = (x + src.width() as f32).min(cx1);
    let bottom = (y + src.height() as f32).min(cy1);
    if right <= left || bottom <= top {
        return;
    }
    let sx = (left - x).floor().max(0.0) as u32;
    let sy = (top - y).floor().max(0.0) as u32;
    if sx >= src.width() || sy >= src.height() {
        return;
    }
    let sw = ((right - left).floor().max(1.0) as u32).min(src.width() - sx);
    let sh = ((bottom - top).floor().max(1.0) as u32).min(src.height() - sy);
    if sw == 0 || sh == 0 {
        return;
    }
    if let Some(part) = src.crop(sx as i32, sy as i32, sw, sh) {
        canvas.draw(&part, left as i32, top as i32, opacity);
    }
}

/// Círculo hueco por píxeles, para el icono de reproducción del panel central.
fn draw_circle_outline(
    canvas: &mut Raster,
    cx: f32,
    cy: f32,
    radius: f32,
    thickness: f32,
    rgba: [u8; 4],
) {
    let x0 = (cx - radius - thickness).floor().max(0.0) as i32;
    let y0 = (cy - radius - thickness).floor().max(0.0) as i32;
    let x1 = (cx + radius + thickness).ceil().min(canvas.width() as f32) as i32;
    let y1 = (cy + radius + thickness).ceil().min(canvas.height() as f32) as i32;
    for py in y0..y1 {
        for px in x0..x1 {
            let dx = px as f32 + 0.5 - cx;
            let dy = py as f32 + 0.5 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if (d - radius).abs() <= thickness * 0.5 {
                canvas.fill_rect(px as f32, py as f32, 1.0, 1.0, rgba);
            }
        }
    }
}

/// Rectángulo con esquinas redondeadas por bandas horizontales de un píxel.
/// Se usa para el fondo de la fila activa del perfil.
fn fill_round_rect(
    canvas: &mut Raster,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    rgba: [u8; 4],
) {
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let r = radius.clamp(0.0, w * 0.5).clamp(0.0, h * 0.5);
    let y0 = y.floor() as i32;
    let y1 = (y + h).ceil() as i32;
    for py in y0..y1 {
        let top = py as f32 + 0.5 - y;
        let bottom = y + h - (py as f32 + 0.5);
        let d = if top < r {
            r - top
        } else if bottom < r {
            r - bottom
        } else {
            0.0
        };
        let inset = if d > 0.0 {
            r - (r * r - d * d).max(0.0).sqrt()
        } else {
            0.0
        };
        let row_w = w - inset * 2.0;
        if row_w > 0.5 {
            canvas.fill_rect(x + inset, py as f32, row_w, 1.0, rgba);
        }
    }
}

/// Formatea milisegundos como `m:ss`.
fn clock(ms: i64) -> String {
    let total = ms / 1000;
    format!("{}:{:02}", total / 60, total % 60)
}
#[cfg(test)]
mod tests {
    use super::*;
    use kumbia_core::lrc;
    use kumbia_paint::{rasterize, Fonts};

    #[test]
    fn el_motor_soporta_el_filtro_de_grosor() {
        let preset = &crate::fonts::LYRIC_FONTS[0];
        let fonts = Fonts::from_data(&[preset.data]);
        let (family, _) = Fonts::inspect_font(preset.data).expect("fuente válida");
        let make = |filter: &str, use_filter: bool| {
            format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" width="600" height="160">{filter}
  <text x="20" y="120" font-family="{}" font-size="80" fill="#FFFFFF"{}>Kumbia</text>
</svg>"##,
                family,
                if use_filter {
                    r#" filter="url(#b)""#
                } else {
                    ""
                },
            )
        };
        let filter = r#"<defs><filter id="b" x="-20%" y="-20%" width="140%" height="140%"><feMorphology operator="dilate" radius="4"/></filter></defs>"#;
        let plain = rasterize(&fonts, &make("", false)).expect("sin filtro");
        let bold = rasterize(&fonts, &make(filter, true)).expect("con filtro");
        let (_, _, plain_w, _) = plain.ink_bbox().expect("tinta normal");
        let (_, _, bold_w, _) = bold.ink_bbox().expect("tinta gruesa");
        assert!(
            bold_w > plain_w + 2,
            "el filtro debe engrosar el glifo: {plain_w} vs {bold_w}"
        );
    }

    fn template() -> Template {
        let raw = include_str!("../../../../templates/LYRICS_H_DER/manifest.json");
        serde_json::from_str(raw).expect("el manifiesto Gradiente debe ser válido")
    }

    fn disco_h(meta: &Meta) -> Renderer {
        disco_h_con_portada(meta, None)
    }

    fn disco_h_con_portada(meta: &Meta, artwork: Option<&[u8]>) -> Renderer {
        let raw = include_str!("../../../../templates/DISCOGRAFIA_H/manifest.json");
        let template: Template =
            serde_json::from_str(raw).expect("el manifiesto de Discografía debe ser válido");
        let skin = Skin::embedded_for("DISCOGRAFIA_H");
        let doc = lrc::parse("[00:01.00] Uno\n[00:03.00] Dos\n");
        Renderer::new(
            skin.fonts(),
            RenderSpec::default(),
            &template,
            &doc,
            10_000,
            &skin,
        )
        .expect("el compositor debe construirse")
        .with_media(meta, artwork, None)
    }

    /// Portada de dos mitades: `left` a la izquierda, `right` a la derecha.
    fn cover_halves(left: [u8; 3], right: [u8; 3]) -> Vec<u8> {
        let mut cover = Raster::new(200, 200);
        cover.fill_rect(0.0, 0.0, 100.0, 200.0, [left[0], left[1], left[2], 255]);
        cover.fill_rect(
            100.0,
            0.0,
            100.0,
            200.0,
            [right[0], right[1], right[2], 255],
        );
        cover
            .encode_png()
            .expect("la portada de prueba debe codificar")
    }

    const RED: [u8; 3] = [220, 40, 40];
    const BLUE: [u8; 3] = [40, 60, 220];

    fn board_rgb(renderer: &Renderer, fx: f32, fy: f32) -> [i32; 3] {
        let x = (fx * renderer.spec.width as f32) as usize;
        let y = (fy * renderer.spec.height as f32) as usize;
        let i = (y * renderer.spec.width as usize + x) * 4;
        let d = renderer.board.data();
        [d[i] as i32, d[i + 1] as i32, d[i + 2] as i32]
    }

    fn retrato(meta: &Meta) -> Renderer {
        retrato_con_offset(meta, 0.0, 0.0)
    }

    fn retrato_con_offset(meta: &Meta, x: f32, y: f32) -> Renderer {
        let raw = include_str!("../../../../templates/DISCOGRAFIA_RETRATO/manifest.json");
        let template: Template =
            serde_json::from_str(raw).expect("el manifiesto de Retrato debe ser válido");
        let skin = Skin::embedded_for("DISCOGRAFIA_RETRATO");
        let doc = lrc::parse("[00:01.00] Uno\n[00:03.00] Dos\n");
        Renderer::new(
            skin.fonts(),
            RenderSpec::default(),
            &template,
            &doc,
            10_000,
            &skin,
        )
        .expect("el compositor debe construirse")
        .with_meta_offset(x, y)
        .with_media(meta, None, None)
    }

    fn retrato_con_portada(meta: &Meta) -> Renderer {
        let raw = include_str!("../../../../templates/DISCOGRAFIA_RETRATO/manifest.json");
        let template: Template =
            serde_json::from_str(raw).expect("el manifiesto de Retrato debe ser válido");
        let skin = Skin::embedded_for("DISCOGRAFIA_RETRATO");
        let doc = lrc::parse("[00:01.00] Uno\n[00:03.00] Dos\n");
        Renderer::new(
            skin.fonts(),
            RenderSpec::default(),
            &template,
            &doc,
            10_000,
            &skin,
        )
        .expect("el compositor debe construirse")
        .with_media(meta, Some(crate::end_screen_assets::LOGO_PNG), None)
    }

    fn retrato_vertical(meta: &Meta) -> Renderer {
        retrato_vertical_con(meta, None)
    }

    fn retrato_vertical_con_portada(meta: &Meta) -> Renderer {
        retrato_vertical_con(meta, Some(crate::end_screen_assets::LOGO_PNG))
    }

    fn retrato_vertical_con(meta: &Meta, artwork: Option<&[u8]>) -> Renderer {
        let raw = include_str!("../../../../templates/DISCOGRAFIA_RETRATO_V/manifest.json");
        let template: Template =
            serde_json::from_str(raw).expect("el manifiesto de Retrato vertical debe ser válido");
        let skin = Skin::embedded_for("DISCOGRAFIA_RETRATO_V");
        let doc = lrc::parse("[00:01.00] Uno\n[00:03.00] Dos\n");
        Renderer::new(
            skin.fonts(),
            RenderSpec::vertical(),
            &template,
            &doc,
            10_000,
            &skin,
        )
        .expect("el compositor debe construirse")
        .with_media(meta, artwork, None)
    }

    #[test]
    fn el_retrato_usa_el_layout_split_player() {
        let renderer = retrato(&Meta::default());
        assert_eq!(renderer.layout, TemplateLayout::SplitPlayer);
    }

    #[test]
    fn el_retrato_vertical_apila_portada_y_panel() {
        let renderer = retrato_vertical(&Meta::default());
        assert_eq!(renderer.layout, TemplateLayout::SplitPlayer);
        let height = renderer.spec.height as f32;
        let artwork = renderer.artwork_region.expect("región de portada");
        assert!(
            artwork.y + artwork.h <= height * 0.5 + 0.5,
            "la portada debe quedar en la mitad superior"
        );
        let ficha = renderer.ficha_region.expect("Retrato vertical tiene ficha");
        assert!(
            ficha.y >= artwork.y + artwork.h,
            "la ficha debe empezar debajo de la portada"
        );
        assert!(renderer.lyric.y + renderer.lyric.h <= renderer.progress.y);
        assert!(
            renderer.progress.y + renderer.progress.h <= height * 0.85 + 0.5,
            "el reproductor debe respetar la zona segura de Shorts"
        );
    }

    #[test]
    fn la_portada_del_retrato_vertical_ocupa_la_mitad_superior() {
        let mut renderer = retrato_vertical_con_portada(&Meta::default());
        let region = renderer.artwork_region.expect("región de portada");
        assert!(
            (region.w - renderer.spec.width as f32).abs() < 0.5,
            "la portada vertical debe ocupar todo el ancho"
        );
        let canvas = renderer.compose(0).clone();
        let crop = |raster: &Raster| {
            raster
                .crop(
                    region.x as i32,
                    region.y as i32,
                    region.w as u32,
                    region.h as u32,
                )
                .expect("recorte de portada")
        };
        assert_ne!(
            crop(&canvas).data(),
            crop(&renderer.board).data(),
            "la portada debe quedar dibujada sobre el panel superior"
        );
    }

    #[test]
    fn el_tablero_vertical_pinta_el_panel_abajo_y_no_a_la_derecha() {
        let meta = Meta::default();
        let gradient = GradientStyle {
            palette: "manual".into(),
            color: Some("#FF0000".into()),
            glow: Some("#FF8800".into()),
            intensity: 1.0,
            direction: GradientDirection::Vertical,
        };
        let mut horizontal = retrato(&meta);
        horizontal.gradient = gradient.clone();
        horizontal.board = horizontal.build_split_board(None);
        let mut vertical = retrato_vertical(&meta);
        vertical.gradient = gradient;
        vertical.board = vertical.build_split_board(None);

        let sample = |raster: &Raster, fx: f32, fy: f32| {
            let x = (fx * raster.width() as f32) as usize;
            let y = (fy * raster.height() as f32) as usize;
            let index = (y * raster.width() as usize + x) * 4;
            let data = raster.data();
            [data[index], data[index + 1], data[index + 2]]
        };
        assert_ne!(
            sample(&horizontal.board, 0.95, 0.05),
            sample(&vertical.board, 0.95, 0.05),
            "en vertical la esquina superior derecha es portada, no panel"
        );
        assert_ne!(
            sample(&vertical.board, 0.95, 0.05),
            sample(&vertical.board, 0.5, 0.75),
            "el panel inferior debe llevar su propio degradado"
        );
    }

    #[test]
    fn el_header_retrato_respeta_el_desplazamiento_una_sola_vez() {
        let meta = Meta {
            artist: Some("Grupo".into()),
            year: Some(1980),
            album: Some("Álbum".into()),
            ..Meta::default()
        };
        let renderer = retrato_con_offset(&meta, 0.1, 0.1);
        let region = renderer.ficha_region.expect("ficha");
        let (_, x, _) = renderer
            .split_header
            .as_ref()
            .and_then(|header| header.meta.first())
            .expect("metadatos del header");
        assert!(
            (*x - region.x).abs() < 0.5,
            "el header debe empezar en la ficha ya desplazada: {x} vs {}",
            region.x
        );
    }

    #[test]
    fn los_metadatos_largos_del_retrato_no_invaden_el_logo() {
        let meta = Meta {
            artist: Some("Orquesta Internacional de la Costa".into()),
            year: Some(1980),
            label: Some("Discográfica Independiente del Pacífico".into()),
            album: Some("Álbum".into()),
            ..Meta::default()
        };
        let renderer = retrato(&meta);
        let region = renderer.ficha_region.expect("ficha");
        let right = renderer
            .split_header
            .as_ref()
            .map(|header| {
                header
                    .meta
                    .iter()
                    .map(|(art, x, _)| *x + art.width() as f32)
                    .fold(region.x, f32::max)
            })
            .unwrap_or(region.x);
        assert!(
            right <= region.x + region.w + 0.5,
            "la línea de metadatos no debe salir de la ficha: {right} vs {}",
            region.x + region.w
        );
    }

    #[test]
    fn album_igual_al_titulo_no_repite_la_cancion() {
        let meta = Meta {
            title: Some("Recuerdos".into()),
            album: Some("Recuerdos".into()),
            ..Meta::default()
        };
        let spec = retrato(&meta).split_header_spec(&meta);
        assert_eq!(spec.title.as_deref(), Some("Recuerdos"));
        assert_eq!(spec.now_playing, None);
        assert!(
            !spec
                .meta
                .iter()
                .any(|(part, _)| *part == SplitMetaPart::Album),
            "el álbum no debe repetir la canción"
        );
    }

    #[test]
    fn la_letra_del_retrato_no_invade_el_reproductor() {
        let mut renderer = retrato(&Meta::default());
        renderer.lyric.y = renderer.progress.y - 20.0;
        renderer.clamp_split_lyric();
        assert!(renderer.lyric.y + renderer.lyric.h <= renderer.progress.y);
    }

    #[test]
    fn el_retrato_permite_subir_la_letra_sin_invadir_la_cabecera() {
        let template = crate::embedded_template("DISCOGRAFIA_RETRATO").unwrap();
        let skin = Skin::embedded_for("DISCOGRAFIA_RETRATO");
        let doc = lrc::parse("[00:01.00] Uno\n");
        let r = Renderer::new(
            skin.fonts(),
            RenderSpec::default(),
            &template,
            &doc,
            10_000,
            &skin,
        )
        .expect("compositor")
        .with_editorial(EditorialStyle {
            lyric_offset: -0.4,
            ..EditorialStyle::default()
        })
        .with_lyric_layout(LyricLayout {
            lines: 2,
            ..LyricLayout::default()
        })
        .with_media(&Meta::default(), None, None);
        let header = r.ficha_region.expect("Retrato tiene cabecera");
        let header_bottom = header.y + header.h;
        assert!(
            r.lyric.y < header_bottom,
            "la región debe poder subir por encima del viejo tope"
        );
        assert!(
            r.lyric.y + r.lyric.h * 0.34 >= header_bottom,
            "la línea activa no debe invadir la cabecera"
        );
    }

    #[test]
    fn el_retrato_no_dibuja_el_marco_glossy() {
        let renderer = retrato(&Meta::default());
        assert!(renderer.glossy);
        assert_eq!(renderer.layout, TemplateLayout::SplitPlayer);
        assert!(!renderer.draws_glossy_frame());
    }

    #[test]
    fn el_fondo_de_discografia_horizontal_deja_ver_la_portada_difuminada() {
        let renderer = disco_h_con_portada(&Meta::default(), Some(&cover_halves(RED, BLUE)));
        assert!(
            renderer.ambient.is_some(),
            "Horizontal declara fondo ambiental"
        );
        let left = board_rgb(&renderer, 0.08, 0.5);
        let right = board_rgb(&renderer, 0.92, 0.5);
        assert!(
            left[0] - left[2] > 25,
            "la izquierda del fondo debe conservar el rojo de la portada, llegó {left:?}"
        );
        assert!(
            right[2] - right[0] > 25,
            "la derecha del fondo debe conservar el azul de la portada, llegó {right:?}"
        );
    }

    #[test]
    fn el_fondo_ambiental_se_regenera_con_cada_portada() {
        let meta = Meta::default();
        let roja_azul = disco_h_con_portada(&meta, Some(&cover_halves(RED, BLUE)));
        let azul_roja = disco_h_con_portada(&meta, Some(&cover_halves(BLUE, RED)));
        let izquierda = (0.08, 0.5);
        let derecha = (0.92, 0.5);

        let antes = board_rgb(&roja_azul, izquierda.0, izquierda.1);
        let despues = board_rgb(&azul_roja, izquierda.0, izquierda.1);
        assert!(
            antes[0] - antes[2] > 25 && despues[2] - despues[0] > 25,
            "la izquierda debe pasar de roja a azul con la portada nueva: {antes:?} → {despues:?}"
        );
        let antes = board_rgb(&roja_azul, derecha.0, derecha.1);
        let despues = board_rgb(&azul_roja, derecha.0, derecha.1);
        assert!(
            antes[2] - antes[0] > 25 && despues[0] - despues[2] > 25,
            "la derecha debe pasar de azul a roja: {antes:?} → {despues:?}"
        );
    }

    #[test]
    fn sin_portada_el_fondo_ambiental_no_muestra_imagen() {
        let meta = Meta::default();
        let con_portada = disco_h_con_portada(&meta, Some(&cover_halves(RED, BLUE)));
        let sin_portada = disco_h(&meta);
        // El respaldo es un color plano de la variación editorial: puede ser
        // cálido, pero no debe repartir colores distintos a cada lado.
        let bias = |renderer: &Renderer, fx: f32| {
            let p = board_rgb(renderer, fx, 0.5);
            p[0] - p[2]
        };
        let plano = (bias(&sin_portada, 0.08) - bias(&sin_portada, 0.92)).abs();
        let textura = (bias(&con_portada, 0.08) - bias(&con_portada, 0.92)).abs();
        assert!(
            plano <= 8,
            "sin portada el fondo debe ser plano, contraste {plano}"
        );
        assert!(
            textura > 60,
            "con portada el fondo debe mostrar su imagen, contraste {textura}"
        );
    }

    #[test]
    fn el_desenfoque_del_fondo_no_toca_la_portada_principal() {
        let renderer = disco_h_con_portada(&Meta::default(), Some(&cover_halves(RED, BLUE)));
        let (artwork, _) = renderer
            .artwork
            .as_ref()
            .expect("la portada debe dibujarse");
        let mut sharp = true;
        for (fx, expected) in [(0.2, RED), (0.8, BLUE)] {
            let x = (fx * artwork.width() as f32) as usize;
            let y = artwork.height() as usize / 2;
            let i = (y * artwork.width() as usize + x) * 4;
            let d = artwork.data();
            for c in 0..3 {
                sharp &= (d[i + c] as i32 - expected[c] as i32).abs() <= 3;
            }
        }
        assert!(
            sharp,
            "la portada principal debe conservar sus colores nítidos"
        );
    }

    #[test]
    fn el_retrato_ignora_zoom_y_encuadre_de_la_portada() {
        let meta = Meta::default();
        let mut zoomed_renderer = retrato(&meta);
        let region = zoomed_renderer.artwork_region.expect("región de portada");
        zoomed_renderer.framing = true;
        zoomed_renderer.artwork_zoom = 2.0;
        zoomed_renderer.artwork_focus_x = 0.1;
        zoomed_renderer.artwork_focus_y = 0.9;
        let decoded = Raster::from_image_bytes(crate::end_screen_assets::LOGO_PNG)
            .expect("el logo debe decodificar");
        let zoomed = zoomed_renderer
            .build_artwork_from(Some(&decoded), region)
            .expect("portada con zoom");

        let mut base_renderer = retrato(&meta);
        base_renderer.framing = true;
        base_renderer.artwork_zoom = 1.0;
        base_renderer.artwork_focus_x = 0.5;
        base_renderer.artwork_focus_y = 0.5;
        let base = base_renderer
            .build_artwork_from(Some(&decoded), region)
            .expect("portada base");

        assert_eq!(
            zoomed.data(),
            base.data(),
            "Retrato no debe aplicar zoom ni punto focal a la portada"
        );
    }

    #[test]
    fn el_ajuste_de_portada_no_cambia_las_plantillas_clasicas() {
        let raw = include_str!("../../../../templates/DISCOGRAFIA_H/manifest.json");
        let template: Template = serde_json::from_str(raw).expect("manifiesto clásico");
        let skin = Skin::embedded_for("DISCOGRAFIA_H");
        let doc = lrc::parse("[00:01.00] Uno\n[00:03.00] Dos\n");
        let make = |fit: ArtworkFit| {
            let mut renderer = Renderer::new(
                skin.fonts(),
                RenderSpec::default(),
                &template,
                &doc,
                10_000,
                &skin,
            )
            .expect("compositor clásico")
            .with_media(&Meta::default(), None, None);
            renderer.artwork_fit = fit;
            let region = renderer.artwork_region.expect("región de portada");
            let decoded = Raster::from_image_bytes(crate::end_screen_assets::LOGO_PNG)
                .expect("el logo debe decodificar");
            renderer
                .build_artwork_from(Some(&decoded), region)
                .expect("portada")
        };
        assert_eq!(
            make(ArtworkFit::Cover).data(),
            make(ArtworkFit::Contain).data(),
            "el ajuste de Retrato no debe alterar las plantillas clásicas"
        );
    }

    #[test]
    fn la_portada_contiene_la_imagen_sin_recortarla() {
        assert_eq!(
            artwork_scale(100.0, 100.0, 200.0, 100.0, ArtworkFit::Cover),
            2.0
        );
        assert_eq!(
            artwork_scale(100.0, 100.0, 200.0, 100.0, ArtworkFit::Contain),
            1.0
        );
    }

    #[test]
    fn el_panel_derecho_usa_el_degradado_configurable() {
        let meta = Meta::default();
        let mut red = retrato(&meta);
        red.gradient = GradientStyle {
            palette: "manual".into(),
            color: Some("#FF0000".into()),
            glow: Some("#FF8800".into()),
            intensity: 1.0,
            direction: GradientDirection::Horizontal,
        };
        red.board = red.build_split_board(None);

        let mut blue = retrato(&meta);
        blue.gradient = GradientStyle {
            palette: "manual".into(),
            color: Some("#0000FF".into()),
            glow: Some("#0088FF".into()),
            intensity: 1.0,
            direction: GradientDirection::Horizontal,
        };
        blue.board = blue.build_split_board(None);

        let sample = |raster: &Raster| {
            let x = raster.width() as usize * 3 / 4;
            let y = raster.height() as usize / 2;
            let index = (y * raster.width() as usize + x) * 4;
            let data = raster.data();
            [data[index], data[index + 1], data[index + 2]]
        };
        assert_ne!(
            sample(&red.board),
            sample(&blue.board),
            "el panel derecho debe seguir el color del degradado"
        );
    }

    #[test]
    fn el_retrato_no_hace_breathe_de_portada() {
        let meta = Meta::default();
        let mut renderer = retrato_con_portada(&meta);
        renderer.breathe = true;
        let region = renderer.artwork_region.expect("región de portada");
        let crop = |canvas: &Raster| {
            canvas
                .crop(
                    region.x as i32,
                    region.y as i32,
                    region.w as u32,
                    region.h as u32,
                )
                .expect("recorte de portada")
        };
        let first = {
            let canvas = renderer.compose(0);
            crop(canvas)
        };
        let second = {
            let canvas = renderer.compose(5_000);
            crop(canvas)
        };
        assert_eq!(
            first.data(),
            second.data(),
            "la portada de Retrato no debe animarse con zoom"
        );
    }

    #[test]
    fn el_retrato_pone_la_cancion_primero_y_los_metadatos_despues() {
        let meta = Meta {
            title: Some("canción en minúscula".into()),
            artist: Some("Grupo Celeste".into()),
            album: Some("Álbum exacto".into()),
            label: Some("Infopesa".into()),
            year: Some(1982),
            ..Meta::default()
        };
        let renderer = retrato(&meta);
        let spec = renderer.split_header_spec(&meta);
        assert_eq!(spec.title.as_deref(), Some("canción en minúscula"));
        assert_eq!(spec.now_playing, None);
        assert_eq!(
            spec.meta,
            vec![
                (SplitMetaPart::Artist, "Grupo Celeste".into()),
                (SplitMetaPart::Album, "Álbum exacto".into()),
                (SplitMetaPart::Year, "1982".into()),
                (SplitMetaPart::Label, "Infopesa".into()),
            ]
        );
    }

    #[test]
    fn sin_album_el_titulo_es_la_cancion_y_el_reproductor_no_la_repite() {
        let meta = Meta {
            title: Some("Solo canción".into()),
            artist: Some("Grupo".into()),
            ..Meta::default()
        };
        let renderer = retrato(&meta);
        let spec = renderer.split_header_spec(&meta);
        assert_eq!(spec.title.as_deref(), Some("Solo canción"));
        assert_eq!(spec.now_playing, None);
    }

    #[test]
    fn ficha_oculta_deja_la_cancion_en_el_reproductor() {
        let meta = Meta {
            title: Some("Solo canción".into()),
            album: Some("Álbum".into()),
            ..Meta::default()
        };
        let mut renderer = retrato(&meta);
        renderer.ficha_level = FichaLevel::Hidden;
        let spec = renderer.split_header_spec(&meta);
        assert_eq!(spec.title, None);
        assert!(spec.meta.is_empty());
        assert_eq!(spec.now_playing.as_deref(), Some("Solo canción"));
    }

    #[test]
    fn ficha_minimal_muestra_solo_el_titulo() {
        let meta = Meta {
            title: Some("Canción".into()),
            artist: Some("Grupo".into()),
            album: Some("Álbum".into()),
            ..Meta::default()
        };
        let mut renderer = retrato(&meta);
        renderer.ficha_level = FichaLevel::Minimal;
        let spec = renderer.split_header_spec(&meta);
        assert!(spec.meta.is_empty());
        assert_eq!(spec.title.as_deref(), Some("Canción"));
        assert_eq!(spec.now_playing, None);
    }

    #[test]
    fn el_retrato_omite_metadatos_vacios_sin_dejar_separadores() {
        let meta = Meta {
            title: Some("Canción".into()),
            artist: Some("Grupo".into()),
            ..Meta::default()
        };
        let renderer = retrato(&meta);
        let spec = renderer.split_header_spec(&meta);
        assert_eq!(spec.meta, vec![(SplitMetaPart::Artist, "Grupo".into())]);
        assert_eq!(spec.title.as_deref(), Some("Canción"));
        assert_eq!(spec.now_playing, None);
    }

    #[test]
    fn el_reproductor_retrato_compone_con_y_sin_onda() {
        let meta = Meta {
            title: Some("Canción".into()),
            album: Some("Álbum".into()),
            ..Meta::default()
        };
        for waveform in [vec![], vec![0.2, 0.8, 0.4, 0.9, 0.3, 0.7]] {
            let mut renderer = retrato(&meta).with_waveform(waveform);
            let region = renderer.progress;
            let canvas = renderer.compose(2_000);
            let mut bright = 0;
            let width = canvas.width();
            let height = canvas.height();
            let start_x = region.x.max(0.0) as u32;
            let end_x = (region.x + region.w).min(width as f32) as u32;
            let start_y = region.y.max(0.0) as u32;
            let end_y = (region.y + region.h).min(height as f32) as u32;
            for y in start_y..end_y {
                for x in start_x..end_x {
                    let index = ((y * width + x) * 4) as usize;
                    let data = canvas.data();
                    if data[index] > 150
                        && data[index + 1] > 150
                        && data[index + 2] > 150
                        && data[index + 3] > 180
                    {
                        bright += 1;
                    }
                }
            }
            assert!(
                bright > 20,
                "el reproductor debe dejar texto/onda visibles en su región"
            );
        }
    }

    #[test]
    fn el_retrato_compone_los_tres_modos_de_letra() {
        let meta = Meta {
            title: Some("Canción".into()),
            artist: Some("Grupo".into()),
            album: Some("Álbum".into()),
            ..Meta::default()
        };
        let mut inks = Vec::new();
        for lines in 1..=3 {
            let mut renderer = retrato(&meta).with_lyric_layout(LyricLayout {
                lines,
                ..LyricLayout::default()
            });
            let region = renderer.lyric;
            let canvas = renderer.compose(4_000);
            let mut ink = 0u64;
            let width = canvas.width();
            let start_x = region.x.max(0.0) as u32;
            let end_x = (region.x + region.w).min(width as f32) as u32;
            let start_y = region.y.max(0.0) as u32;
            let end_y = (region.y + region.h).min(canvas.height() as f32) as u32;
            for y in start_y..end_y {
                for x in start_x..end_x {
                    let index = ((y * width + x) * 4) as usize;
                    let data = canvas.data();
                    let value =
                        data[index] as u64 + data[index + 1] as u64 + data[index + 2] as u64;
                    if value > 90 {
                        ink += value;
                    }
                }
            }
            assert!(ink > 0, "modo {lines} sin letra visible");
            inks.push(ink);
        }
        assert!(
            inks[2] > inks[0],
            "el modo de tres líneas debe añadir contexto: {:?}",
            inks
        );
    }

    #[test]
    fn el_estilo_instrumental_se_resuelve_por_familia() {
        let cases = [
            ("LYRICS_H_DER", InstrumentalStyle::Cinematic),
            ("EDITORIAL_H", InstrumentalStyle::Editorial),
            ("DISCOGRAFIA_H", InstrumentalStyle::Glossy),
        ];
        for (id, expected) in cases {
            let template = crate::embedded_template(id).expect(id);
            assert_eq!(InstrumentalStyle::for_template(&template), expected, "{id}");
        }
    }

    #[test]
    fn todas_las_plantillas_resuelven_un_estilo_instrumental() {
        for item in crate::template_catalog() {
            let template = crate::embedded_template(&item.id).expect(&item.id);
            let family = crate::templates::resolve_family(&template);
            let expected = match family.as_str() {
                "lyrics" => InstrumentalStyle::Cinematic,
                "editorial" => InstrumentalStyle::Editorial,
                "discografia" => InstrumentalStyle::Glossy,
                _ => InstrumentalStyle::Chicha,
            };
            assert_eq!(
                InstrumentalStyle::for_template(&template),
                expected,
                "{}",
                item.id
            );
        }
    }

    #[test]
    fn el_rail_se_dibuja_en_las_catorce_plantillas() {
        for item in crate::template_catalog() {
            let template = crate::embedded_template(&item.id).expect(&item.id);
            let skin = Skin::embedded_for(&item.id);
            let doc = lrc::parse("[00:10.00] Uno\n[00:14.00] ♪\n[00:26.00] Dos\n");
            let spec = if item.format == "vertical" {
                RenderSpec::vertical()
            } else {
                RenderSpec::default()
            };
            let mut r = Renderer::new(skin.fonts(), spec, &template, &doc, 60_000, &skin)
                .expect("compositor")
                .with_media(&meta_completa(), None, None);
            r.canvas.copy_from(&r.board);
            let before = r.canvas.data().to_vec();
            r.draw_instrumental(15_000, 13_500, Some(26_000));
            assert_ne!(before, r.canvas.data(), "{} no dibujó el raíl", item.id);
        }
    }

    #[test]
    fn editorial_y_discografia_dibujan_sin_nota_de_piel() {
        for id in [
            "EDITORIAL_H",
            "EDITORIAL_V",
            "DISCOGRAFIA_H",
            "DISCOGRAFIA_V",
        ] {
            let template = crate::embedded_template(id).expect(id);
            let skin = Skin::embedded_for(id);
            assert!(
                skin.note_svg.is_none(),
                "{id} ya no debería necesitar note.svg"
            );
            let doc = lrc::parse("[00:10.00] Uno\n[00:14.00] ♪\n[00:26.00] Dos\n");
            let mut r = Renderer::new(
                skin.fonts(),
                RenderSpec::default(),
                &template,
                &doc,
                60_000,
                &skin,
            )
            .expect("compositor")
            .with_media(&meta_completa(), None, None);
            r.canvas.copy_from(&r.board);
            let before = r.canvas.data().to_vec();
            r.draw_instrumental(15_000, 13_500, Some(26_000));
            assert_ne!(before, r.canvas.data(), "{id} no dibujó el raíl");
        }
    }

    #[test]
    fn el_interludio_no_dibuja_la_siguiente_linea() {
        let template = crate::embedded_template("LYRICS_H_DER").unwrap();
        let skin = Skin::embedded_for("LYRICS_H_DER");
        let doc = lrc::parse("[00:10.00] Uno\n[00:14.00] ♪\n[00:26.00] Dos\n");
        let mut r = Renderer::new(
            skin.fonts(),
            RenderSpec::default(),
            &template,
            &doc,
            60_000,
            &skin,
        )
        .expect("compositor")
        .with_media(&meta_completa(), None, None);
        r.canvas.copy_from(&r.board);
        r.draw_lyrics(
            Display::Instrumental {
                since_ms: 13_500,
                until_ms: Some(26_000),
            },
            15_000,
        );
        let only_rail = r.canvas.data().to_vec();
        r.canvas.copy_from(&r.board);
        r.draw_instrumental(15_000, 13_500, Some(26_000));
        assert_eq!(only_rail, r.canvas.data());
    }

    #[test]
    fn el_barrido_del_ecualizador_no_depende_del_resaltado() {
        let render = |wipe: bool| {
            let template = crate::embedded_template("LYRICS_H_DER").expect("Gradiente");
            let skin = Skin::embedded_for("LYRICS_H_DER");
            let doc = lrc::parse("[00:10.00] Uno\n[00:14.00] ♪\n[00:26.00] Dos\n");
            let mut r = Renderer::new(
                skin.fonts(),
                RenderSpec::default(),
                &template,
                &doc,
                60_000,
                &skin,
            )
            .expect("compositor")
            .with_wipe(wipe)
            .with_media(&meta_completa(), None, None);
            r.compose(20_000).data().to_vec()
        };
        assert_eq!(render(true), render(false));
    }

    #[test]
    fn el_tamano_del_grupo_agranda_la_ficha() {
        let template = crate::embedded_template("LYRICS_H_DER").expect("Gradiente");
        let skin = Skin::embedded_for("LYRICS_H_DER");
        let doc = lrc::parse("[00:10.00] Uno\n[00:14.00] ♪\n[00:26.00] Dos\n");
        let build = |scale: f32| {
            Renderer::new(
                skin.fonts(),
                RenderSpec::default(),
                &template,
                &doc,
                60_000,
                &skin,
            )
            .expect("compositor")
            .with_editorial(EditorialStyle {
                meta_group_scale: scale,
                ..EditorialStyle::default()
            })
            .with_media(&meta_completa(), None, None)
        };
        let base_r = build(1.0);
        let r = build(2.0);
        let (_, region) = r.ficha.as_ref().expect("ficha");
        let base = base_r.ficha_region.expect("región base");
        assert!(region.h > base.h);
        assert!(region.w > base.w);
        assert!(
            (r.ficha_region.expect("región").x - base.x).abs() < 0.5,
            "agrandar el grupo no debe moverlo de lado"
        );
    }

    #[test]
    fn el_tamano_del_grupo_no_mueve_de_lado_la_cabecera() {
        for id in ["DISCOGRAFIA_RETRATO", "LYRICS_H_IZQ", "EDITORIAL_H"] {
            let template = crate::embedded_template(id).expect("plantilla");
            let skin = Skin::embedded_for(id);
            let doc = doc();
            let build = |scale: f32| {
                Renderer::new(
                    skin.fonts(),
                    RenderSpec::default(),
                    &template,
                    &doc,
                    10_000,
                    &skin,
                )
                .expect("compositor")
                .with_editorial(EditorialStyle {
                    meta_group_scale: scale,
                    ..EditorialStyle::default()
                })
                .with_media(&meta_completa(), None, None)
            };
            let base = build(1.0);
            let big = build(2.0);
            let base_x = base.ficha_region.expect("ficha base").x;
            let big_region = big.ficha_region.expect("ficha escalada");
            assert!(
                (big_region.x - base_x).abs() < 0.5,
                "{id}: el grupo se corrió de lado: {} -> {}",
                base_x,
                big_region.x
            );
            if let (Some(base_header), Some(big_header)) =
                (base.split_header.as_ref(), big.split_header.as_ref())
            {
                if let (Some((_, bx, _)), Some((_, tx, _))) =
                    (base_header.meta.first(), big_header.meta.first())
                {
                    assert!((tx - bx).abs() < 0.5, "{id}: la cabecera se movió de lado");
                }
                if let (Some((_, bx, _)), Some((_, tx, _))) =
                    (&base_header.title, &big_header.title)
                {
                    assert!((tx - bx).abs() < 0.5, "{id}: el título se movió de lado");
                }
            }
        }
    }

    #[test]
    fn el_estilo_instrumental_usa_la_familia_resuelta() {
        let mut template = crate::embedded_template("LYRICS_H_DER").expect("lyrics");
        template.family.clear();
        template.backdrop = kumbia_core::BackdropMode::Gradient;
        assert_eq!(
            InstrumentalStyle::for_template(&template),
            InstrumentalStyle::Cinematic
        );
    }

    #[test]
    fn el_ecualizador_cinematico_usa_la_tinta_viva() {
        let template = crate::embedded_template("LYRICS_H_DER").expect("lyrics");
        let skin = Skin::embedded_for("LYRICS_H_DER");
        let doc = lrc::parse("[00:10.00] Uno\n[00:14.00] ♪\n[00:26.00] Dos\n");
        let renderer = Renderer::new(
            skin.fonts(),
            RenderSpec::default(),
            &template,
            &doc,
            60_000,
            &skin,
        )
        .expect("compositor");
        let colors = renderer.instrumental_colors(InstrumentalStyle::Cinematic);
        let live = parse_hex_color(renderer.look.palette.a).expect("paleta");
        assert_eq!(&colors.ink[..3], &live);
        assert_eq!(colors.ink[3], 255);
    }

    #[test]
    fn el_ecualizador_usa_el_color_manual_de_la_letra() {
        for id in ["LYRICS_H_DER", "EDITORIAL_H", "DISCOGRAFIA_H"] {
            let template = crate::embedded_template(id).expect(id);
            let skin = Skin::embedded_for(id);
            let doc = lrc::parse("[00:10.00] Uno\n[00:14.00] \n[00:26.00] Dos\n");
            let r = Renderer::new(
                skin.fonts(),
                RenderSpec::default(),
                &template,
                &doc,
                60_000,
                &skin,
            )
            .expect("compositor")
            .with_lyric_layout(LyricLayout {
                color: Some("#22E5A5".into()),
                ..LyricLayout::default()
            });
            let colors = r.instrumental_colors(r.instrumental_style);
            assert_eq!(
                &colors.fill[..3],
                &[0x22, 0xE5, 0xA5],
                "{id}: el relleno del ecualizador debe usar el color de la letra"
            );
            assert_eq!(
                &colors.glow[..3],
                &[0x22, 0xE5, 0xA5],
                "{id}: el resplandor del ecualizador debe usar el color de la letra"
            );
            assert_eq!(colors.fill[3], 255);
        }
    }

    #[test]
    fn el_ecualizador_no_dibuja_contexto_en_tres_lineas() {
        let template = crate::embedded_template("LYRICS_H_DER").unwrap();
        let skin = Skin::embedded_for("LYRICS_H_DER");
        let doc = lrc::parse("[00:10.00] Uno\n[00:14.00] ♪\n[00:26.00] Dos\n");
        let mut r = Renderer::new(
            skin.fonts(),
            RenderSpec::default(),
            &template,
            &doc,
            60_000,
            &skin,
        )
        .expect("compositor")
        .with_lyric_layout(LyricLayout {
            lines: 3,
            ..LyricLayout::default()
        })
        .with_media(&meta_completa(), None, None);
        r.canvas.copy_from(&r.board);
        r.draw_lyrics(
            Display::Instrumental {
                since_ms: 13_500,
                until_ms: Some(26_000),
            },
            15_000,
        );
        let only_equalizer = r.canvas.data().to_vec();
        r.canvas.copy_from(&r.board);
        r.draw_instrumental(15_000, 13_500, Some(26_000));
        assert_eq!(only_equalizer, r.canvas.data());
    }

    #[test]
    fn las_plantillas_clasicas_siguen_en_classic() {
        for id in ["DISCOGRAFIA_H", "DISCOGRAFIA_V"] {
            let template = crate::embedded_template(id).expect("plantilla clásica");
            assert_eq!(template.layout, TemplateLayout::Classic);
        }
    }

    #[test]
    fn la_cabecera_glossy_conserva_el_texto_y_solo_separa_entre_datos() {
        let meta = Meta {
            title: Some("canción en minúscula".into()),
            artist: Some("Grupo Celeste".into()),
            album: Some("Sentimientos".into()),
            label: Some("Infopesa".into()),
            year: Some(1982),
            ..Meta::default()
        };
        let renderer = disco_h(&meta);

        let fields = renderer.glossy_header_fields(&meta);
        let texts: Vec<&str> = fields.iter().map(|(text, _, _, _)| text.as_str()).collect();
        assert_eq!(
            texts,
            vec![
                "canción en minúscula",
                "Grupo Celeste",
                "Sentimientos",
                "Infopesa",
                "1982"
            ],
            "la cabecera no debe cambiar mayúsculas ni el orden"
        );

        let header = renderer
            .glossy_header
            .expect("la cabecera debe construirse");
        assert_eq!(header.items.len(), 5);
        assert_eq!(
            header.bars.len(),
            header.items.len() - 1,
            "debe haber una barra entre cada par de datos"
        );

        let first = &header.items[0];
        let first_end = first.1 + first.0.width() as f32;
        assert!(
            header.bars[0].0 > first_end,
            "no debe haber una barra antes del primer dato"
        );
        let last = header.items.last().expect("último dato");
        assert!(
            header.bars.last().expect("última barra").0 < last.1,
            "no debe haber una barra después del último dato"
        );
    }

    #[test]
    fn la_cabecera_glossy_omite_vacios_y_no_deja_barras_en_los_extremos() {
        let meta = Meta {
            title: Some("Solo un título".into()),
            artist: None,
            album: Some("Un álbum".into()),
            label: None,
            year: None,
            ..Meta::default()
        };
        let renderer = disco_h(&meta);

        let fields = renderer.glossy_header_fields(&meta);
        let texts: Vec<&str> = fields.iter().map(|(text, _, _, _)| text.as_str()).collect();
        assert_eq!(texts, vec!["Solo un título", "Un álbum"]);

        let header = renderer
            .glossy_header
            .expect("la cabecera debe construirse");
        assert_eq!(header.items.len(), 2);
        assert_eq!(header.bars.len(), 1);
        let first = &header.items[0];
        let last = &header.items[1];
        assert!(header.bars[0].0 > first.1 + first.0.width() as f32);
        assert!(header.bars[0].0 < last.1);
    }

    #[test]
    fn la_cabecera_glossy_al_doble_de_tamano_aprovecha_el_espacio_ausente() {
        let build = |meta: &Meta| {
            let template = crate::embedded_template("DISCOGRAFIA_V").expect("DISCOGRAFIA_V");
            let skin = Skin::embedded_for("DISCOGRAFIA_V");
            let doc = lrc::parse("[00:01.00] Uno\n[00:03.00] Dos\n");
            Renderer::new(
                skin.fonts(),
                RenderSpec::vertical(),
                &template,
                &doc,
                10_000,
                &skin,
            )
            .expect("el compositor debe construirse")
            .with_editorial(EditorialStyle {
                meta_group_scale: 2.0,
                ..EditorialStyle::default()
            })
            .with_media(meta, None, None)
        };
        let completa = Meta {
            title: Some("Regalo divino".into()),
            artist: Some("Grupo Celeste".into()),
            album: Some("Dos Milenios de Tecnocumbia".into()),
            label: Some("Infopesa".into()),
            year: Some(2000),
            ..Meta::default()
        };
        let mut sin_album = completa.clone();
        sin_album.album = None;

        let con_todo = build(&completa);
        let sin = build(&sin_album);
        let alto_con = con_todo.glossy_header.as_ref().expect("cabecera").items[0]
            .0
            .height();
        let alto_sin = sin.glossy_header.as_ref().expect("cabecera").items[0]
            .0
            .height();
        assert!(
            alto_sin > alto_con,
            "sin el álbum largo, el título debe quedar más grande ({alto_sin} vs {alto_con})"
        );
        for renderer in [&con_todo, &sin] {
            let header = renderer.glossy_header.as_ref().expect("cabecera");
            let (last, x, _, _) = header.items.last().expect("último dato");
            assert!(
                x + last.width() as f32 <= renderer.spec.width as f32,
                "la cabecera no debe salirse del cuadro: fin {} ancho {}",
                x + last.width() as f32,
                renderer.spec.width
            );
        }
    }

    #[test]
    fn la_letra_no_invade_la_cabecera_glossy() {
        let raw = include_str!("../../../../templates/DISCOGRAFIA_H/manifest.json");
        let template: Template =
            serde_json::from_str(raw).expect("el manifiesto de Discografía debe ser válido");
        let skin = Skin::embedded_for("DISCOGRAFIA_H");
        let doc = lrc::parse("[00:01.00] Uno\n[00:03.00] Dos\n");
        let editorial = EditorialStyle {
            lyric_offset: -0.2,
            ..Default::default()
        };
        let renderer = Renderer::new(
            skin.fonts(),
            RenderSpec::default(),
            &template,
            &doc,
            10_000,
            &skin,
        )
        .expect("el compositor debe construirse")
        .with_editorial(editorial)
        .with_media(&Meta::default(), None, None);

        let header = renderer.ficha_region.expect("la cabecera tiene región");
        assert!(
            renderer.lyric.y >= header.y + header.h,
            "la letra no debe tapar la cabecera"
        );
    }

    fn doc() -> LyricDoc {
        lrc::parse("[00:01.00] Primera línea\n[00:03.00] Segunda línea\n")
    }

    fn build(doc: &LyricDoc, duration_ms: i64) -> Renderer {
        let skin = Skin::embedded_for("LYRICS_H_DER");
        let template = template();
        let look = crate::manifest_look(&template);
        let fonts = skin.fonts_for_roles(&[
            &look.lyric_font,
            &look.title_font,
            &look.meta_font,
            &look.ui_font,
        ]);
        Renderer::new(
            fonts,
            RenderSpec::default(),
            &template,
            doc,
            duration_ms,
            &skin,
        )
        .expect("el compositor debe construirse")
        .with_lyric_font(look.lyric_font.clone())
        .with_cinematic_fonts(
            look.title_font.clone(),
            look.meta_font.clone(),
            look.ui_font.clone(),
        )
        .with_look(look.look)
    }

    #[test]
    fn el_desplazamiento_de_pista_mueve_el_grupo_sin_tocar_letra_ni_tiempo() {
        let doc = doc();
        let base = build(&doc, 10_000);
        let shifted = build(&doc, 10_000).with_meta_offset(0.1, 0.05);
        let base_ficha = base.ficha_region.expect("T1 tiene ficha");
        let shifted_ficha = shifted.ficha_region.expect("T1 tiene ficha");
        assert!(shifted_ficha.x > base_ficha.x);
        assert!(shifted_ficha.y > base_ficha.y);
        assert_eq!(shifted.progress.x, base.progress.x);
        assert_eq!(shifted.progress.y, base.progress.y);
        assert_eq!(shifted.lyric.x, base.lyric.x);
        assert_eq!(shifted.lyric.y, base.lyric.y);
    }

    #[test]
    fn el_color_manual_solo_pinta_la_linea_activa() {
        let look = Look::default();
        let style = LineStyle {
            look: &look,
            family: "Sora",
            weight: 700,
            faux: 0.0,
            color: Some("#00FF00"),
            next_color: None,
            align: TextAlign::Center,
            line_height: 1.0,
            tracking: 0.0,
            ink: None,
            stroke_scale: 0.0,
            rotation: 0.0,
        };
        let next = line_svg("Hola", 100.0, Variant::Next, &style);
        assert!(next.contains("#D6D6D6"));
        assert!(!next.contains("#00FF00"));
    }

    #[test]
    fn el_color_de_letra_siguiente_se_aplica_al_contexto() {
        let look = Look::default();
        let style = LineStyle {
            look: &look,
            family: "Sora",
            weight: 700,
            faux: 0.0,
            color: Some("#FF0000"),
            next_color: Some("#00FF00"),
            align: TextAlign::Center,
            line_height: 1.0,
            tracking: 0.0,
            ink: None,
            stroke_scale: 0.0,
            rotation: 0.0,
        };
        let next = line_svg("Hola", 100.0, Variant::Next, &style);
        assert!(next.contains("fill=\"#00FF00\""), "{next}");
        assert!(!next.contains("#D6D6D6"), "{next}");
        assert!(!next.contains("#FF0000"), "{next}");
        let wrapped = line_svg_wrapped("Hola", "mundo", 100.0, Variant::Next, &style);
        assert!(wrapped.contains("fill=\"#00FF00\""), "{wrapped}");
        assert!(!wrapped.contains("#D6D6D6"), "{wrapped}");
    }

    #[test]
    fn el_resaltado_por_palabra_avanza_en_orden_de_lectura() {
        let text = "Mi viejo callejón ya no eres como ayer";
        let raw = format!("[00:01.00] {text}\n[00:06.00] Otra línea distinta\n");
        let doc = lrc::parse(&raw);
        let mut r = build(&doc, 10_000);
        let size = r.active_size();
        let line = r
            .line_art(text, Variant::Active, size)
            .expect("la línea debe rasterizar");
        let words = line.words.clone().expect("debe detectar las palabras");
        assert_eq!(words.len(), text.split_whitespace().count());
        for pair in words.windows(2) {
            if pair[1].y == pair[0].y {
                assert!(
                    pair[1].x >= pair[0].x + pair[0].w,
                    "las palabras no deben solaparse: {:?} vs {:?}",
                    pair[0],
                    pair[1]
                );
            } else {
                assert!(
                    pair[1].y > pair[0].y,
                    "las palabras deben seguir el orden de lectura: {:?} vs {:?}",
                    pair[0],
                    pair[1]
                );
            }
        }
        // Todas las palabras deben medir algo y quedar dentro del raster.
        for word in words.iter() {
            assert!(word.w > 0 && word.h > 0);
            assert!(word.x + word.w <= line.raster.width());
            assert!(word.y + word.h <= line.raster.height());
        }

        let x = r.lyric_x(line.raster.width() as f32);
        let y = (r.lyric.y + r.lyric.h * 0.34) as i32;
        let words_for_draw = words.clone();
        let changed = |progress: f32, rect: WordRect| {
            let mut rr = build(&doc, 10_000);
            rr.canvas.copy_from(&rr.board);
            rr.draw_word_highlight_line(
                line.raster.as_ref(),
                words_for_draw.as_slice(),
                x,
                y,
                1.0,
                progress,
            );
            let width = rr.canvas.width() as usize;
            let height = rr.canvas.height() as usize;
            let mut pixels = 0usize;
            for py in rect.y..rect.y + rect.h {
                for px in rect.x..rect.x + rect.w {
                    let cx = x + px as i32;
                    let cy = y + py as i32;
                    if cx < 0 || cy < 0 || cx as usize >= width || cy as usize >= height {
                        continue;
                    }
                    let index = (cy as usize * width + cx as usize) * 4;
                    if rr.canvas.data()[index..index + 4] != rr.board.data()[index..index + 4] {
                        pixels += 1;
                    }
                }
            }
            pixels
        };

        // La primera palabra se enciende entera desde el primer tramo; la
        // siguiente espera su turno y tampoco se recorta a medias.
        let first_full = changed(0.02, words[0]);
        assert!(first_full > 0);
        assert_eq!(changed(0.1, words[0]), first_full);
        let last = words[words.len() - 1];
        assert_eq!(changed(0.02, last), 0);
        assert_eq!(changed(0.02, words[1]), 0);
        let second_start = words[0].w as f32 / words.iter().map(|w| w.w.max(1) as f32).sum::<f32>();
        let second_full = changed(second_start + 0.02, words[1]);
        assert!(second_full > 0);
        assert_eq!(
            changed(second_start + 0.1, words[1]),
            second_full,
            "la segunda palabra aparece completa, sin barrido interno"
        );
        assert!(changed(0.999, last) > 0);
    }

    #[test]
    fn el_resaltado_por_palabra_tambien_reconoce_lineas_partidas() {
        let text = "Cuando por la mañana se oye un lamento muy largo de verdad";
        let raw = format!("[00:01.00] {text}\n");
        let doc = lrc::parse(&raw);
        let mut r = build(&doc, 10_000);
        let size = r.active_size();
        let line = r
            .line_art(text, Variant::Active, size)
            .expect("la línea debe rasterizar");
        let words = line.words.expect("debe detectar palabras");
        assert_eq!(words.len(), text.split_whitespace().count());
        assert!(words.iter().all(|word| word.w > 0 && word.h > 0));
    }

    #[test]
    fn highlight_y_colores_de_contexto_funcionan_en_todo_el_catalogo() {
        let doc = lrc::parse(
            "[00:01.00] Mi viejo callejón ya no eres como ayer\n\
             [00:05.00] Otra línea distinta\n\
             [00:09.00] Tercera línea final\n",
        );
        for entry in crate::template_catalog() {
            if entry.hidden || entry.id == crate::ROCKOLA_TEMPLATE_ID {
                continue;
            }
            let template = crate::embedded_template(&entry.id).expect("plantilla");
            let skin = Skin::embedded_for(&entry.id);
            let look = crate::manifest_look(&template);
            let spec = if entry.format == "vertical" {
                RenderSpec {
                    width: 360,
                    height: 640,
                    fps: 30,
                    crf: 28,
                }
            } else {
                RenderSpec {
                    width: 640,
                    height: 360,
                    fps: 30,
                    crf: 28,
                }
            };
            let frame = |highlight: HighlightMode, layout: LyricLayout, t_ms: i64| {
                let mut renderer = crate::renderer_from_look(
                    &skin,
                    &spec,
                    &template,
                    &doc,
                    30_000,
                    &Meta::default(),
                    None,
                    &look,
                    None,
                    None,
                    None,
                    &[],
                    30_000,
                )
                .expect("compositor");
                renderer = renderer.with_highlight(highlight).with_lyric_layout(layout);
                renderer.compose(t_ms).data().to_vec()
            };
            let base = LyricLayout {
                lines: 3,
                ..LyricLayout::default()
            };
            let wipe = frame(HighlightMode::Wipe, base.clone(), 2_500);
            let full = frame(HighlightMode::Full, base.clone(), 2_500);
            let word = frame(HighlightMode::Word, base.clone(), 2_500);
            assert!(
                wipe != full,
                "{}: barrido y completo deben diferir",
                entry.id
            );
            assert!(
                word != full,
                "{}: el resaltado por palabra debe diferir de completo a mitad de línea",
                entry.id
            );
            // El corte del barrido puede caer justo en un espacio y coincidir
            // con la frontera entre palabras en un instante dado; se prueban
            // varios tramos para confirmar que son efectos distintos.
            let differs_from_wipe = [2_200, 2_500, 2_800].into_iter().any(|t_ms| {
                frame(HighlightMode::Word, base.clone(), t_ms)
                    != frame(HighlightMode::Wipe, base.clone(), t_ms)
            });
            assert!(
                differs_from_wipe,
                "{}: el resaltado por palabra debe diferir del barrido continuo",
                entry.id
            );

            let base_frame = frame(HighlightMode::Full, base.clone(), 6_500);
            let active = frame(
                HighlightMode::Full,
                LyricLayout {
                    color: Some("#FF0000".into()),
                    ..base.clone()
                },
                6_500,
            );
            let context = frame(
                HighlightMode::Full,
                LyricLayout {
                    next_color: Some("#00FF00".into()),
                    ..base.clone()
                },
                6_500,
            );
            assert!(
                base_frame != active,
                "{}: el color de la letra activa no tiene efecto",
                entry.id
            );
            assert!(
                base_frame != context,
                "{}: el color de la línea siguiente/anterior no tiene efecto",
                entry.id
            );
        }
    }

    fn test_png(rgb: [u8; 3]) -> Vec<u8> {
        let mut raster = Raster::new(64, 64);
        raster.fill([rgb[0], rgb[1], rgb[2], 255]);
        raster.encode_png().expect("png de prueba")
    }

    fn pixel_at(raster: &Raster, x: f32, y: f32) -> [u8; 3] {
        let px = x.round().clamp(0.0, raster.width() as f32 - 1.0) as usize;
        let py = y.round().clamp(0.0, raster.height() as f32 - 1.0) as usize;
        let at = (py * raster.width() as usize + px) * 4;
        let data = raster.data();
        [data[at], data[at + 1], data[at + 2]]
    }

    fn chroma(rgb: [u8; 3]) -> u8 {
        rgb.iter().copied().max().unwrap_or(0) - rgb.iter().copied().min().unwrap_or(0)
    }

    fn rockola_test_renderer(template_id: &str) -> Renderer {
        let template = crate::embedded_template(template_id).expect("plantilla rockola");
        let skin = Skin::embedded_for(template_id);
        let spec = RenderSpec {
            width: 960,
            height: 540,
            fps: 30,
            crf: 20,
        };
        let doc = LyricDoc::default();
        let meta = Meta::default();
        let look = crate::manifest_look(&template);
        let renderer = crate::renderer_from_look(
            &skin,
            &spec,
            &template,
            &doc,
            90_000,
            &meta,
            None,
            &look,
            None,
            None,
            None,
            &[],
            90_000,
        )
        .expect("compositor rockola");
        let segments = vec![
            RockolaSegmentView {
                start_ms: 0,
                end_ms: 30_000,
                title: Some("Tema A1".into()),
                artist: Some("Artista".into()),
                album: Some("Álbum A".into()),
                year: Some(2001),
                lyrics: vec!["Primera línea".into(), "Segunda línea".into()],
            },
            RockolaSegmentView {
                start_ms: 30_000,
                end_ms: 60_000,
                title: Some("Tema A2".into()),
                artist: Some("Artista".into()),
                album: Some("Álbum A".into()),
                year: Some(2001),
                lyrics: vec!["Otra letra distinta".into()],
            },
            RockolaSegmentView {
                start_ms: 60_000,
                end_ms: 90_000,
                title: Some("Tema B1".into()),
                artist: Some("Artista".into()),
                album: Some("Álbum B".into()),
                year: Some(2005),
                lyrics: Vec::new(),
            },
        ];
        let cues = vec![RockolaCueView {
            start_ms: 0,
            end_ms: 90_000,
            caption: Some("2001–2005".into()),
        }];
        let red = test_png([220, 40, 40]);
        let blue = test_png([40, 90, 220]);
        let photo = test_png([60, 110, 150]);
        renderer.with_rockola(
            segments,
            cues,
            vec![Some(red.clone()), Some(red), Some(blue)],
            vec![Some(photo.clone())],
            vec![photo],
            600,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn rockola_renderer_custom(
        template_id: &str,
        segments: Vec<RockolaSegmentView>,
        cues: Vec<RockolaCueView>,
        artworks: Vec<Option<Vec<u8>>>,
        photos: Vec<Option<Vec<u8>>>,
        cue_images: Vec<Vec<u8>>,
        duration_ms: i64,
    ) -> Renderer {
        let template = crate::embedded_template(template_id).expect("plantilla rockola");
        let skin = Skin::embedded_for(template_id);
        let spec = RenderSpec {
            width: 960,
            height: 540,
            fps: 30,
            crf: 20,
        };
        let look = crate::manifest_look(&template);
        crate::renderer_from_look(
            &skin,
            &spec,
            &template,
            &LyricDoc::default(),
            duration_ms,
            &Meta::default(),
            None,
            &look,
            None,
            None,
            None,
            &[],
            duration_ms,
        )
        .expect("compositor rockola")
        .with_rockola(segments, cues, artworks, photos, cue_images, 600)
    }

    fn editorial_regions() -> (Pixels, Pixels, Pixels, Pixels) {
        let template = crate::embedded_template(crate::ROCKOLA_EDITORIAL_TEMPLATE_ID).unwrap();
        let reg = |name: &str| {
            Pixels::from_region(template.region(name).expect("región editorial"), 960, 540)
        };
        (
            reg("album_cover"),
            reg("lyrics"),
            reg("index"),
            reg("carousel"),
        )
    }

    fn perfil_album_centers() -> [(f32, f32); 2] {
        let template = crate::embedded_template(crate::ROCKOLA_PERFIL_TEMPLATE_ID).unwrap();
        let mosaic = Pixels::from_region(template.region("mosaic").unwrap(), 960, 540);
        let header_h = (mosaic.h * 0.09).clamp(18.0, 32.0);
        let inner = Pixels {
            x: mosaic.x,
            y: mosaic.y + header_h,
            w: mosaic.w,
            h: (mosaic.h - header_h).max(1.0),
        };
        let (_cols, tile, _label_h, gap) = rp_grid_layout(inner, 2);
        let cy = mosaic.y + header_h + tile * 0.5;
        [
            (mosaic.x + tile * 0.5, cy),
            (mosaic.x + tile + gap + tile * 0.5, cy),
        ]
    }

    #[test]
    fn el_perfil_de_rockola_sincroniza_fila_portada_y_reproductor() {
        let mut r = rockola_test_renderer(crate::ROCKOLA_PERFIL_TEMPLATE_ID);
        let [(ax, ay), (bx, by)] = perfil_album_centers();

        let first = r.compose(7_000).data().to_vec();
        let frame1 = r.compose(7_000);
        let album_a1 = pixel_at(frame1, ax, ay);
        let album_b1 = pixel_at(frame1, bx, by);
        assert!(
            chroma(album_a1) > 60,
            "álbum A activo a color: {album_a1:?}"
        );
        assert!(
            chroma(album_b1) < 8,
            "álbum B inactivo en gris: {album_b1:?}"
        );

        // Segunda canción del mismo álbum: la fila activa cambia, la portada
        // de A permanece a color y B sigue en gris.
        let frame2 = r.compose(37_000);
        let frame2_bytes = frame2.data().to_vec();
        assert!(frame2_bytes != first, "la fila activa debe trasladarse");
        let album_a2 = pixel_at(frame2, ax, ay);
        let album_b2 = pixel_at(frame2, bx, by);
        assert!(chroma(album_a2) > 60, "álbum A sigue activo: {album_a2:?}");
        assert!(chroma(album_b2) < 8, "álbum B sigue en gris: {album_b2:?}");

        // Tercera canción de otro álbum: el foco pasa a B.
        let frame3 = r.compose(67_000);
        let album_a3 = pixel_at(frame3, ax, ay);
        let album_b3 = pixel_at(frame3, bx, by);
        assert!(chroma(album_a3) < 8, "álbum A pasa a gris: {album_a3:?}");
        assert!(chroma(album_b3) > 60, "álbum B pasa a color: {album_b3:?}");

        // Mismo instante = mismo fotograma (pausa/reanudación determinista).
        assert_eq!(frame2_bytes, r.compose(37_000).data().to_vec());
    }

    #[test]
    fn el_perfil_de_rockola_transiciona_portada_e_indicador_sin_saltos() {
        let mut r = rockola_test_renderer(crate::ROCKOLA_PERFIL_TEMPLATE_ID);
        let [(ax, ay), (bx, by)] = perfil_album_centers();
        let before = r.compose(59_999).data().to_vec();
        let mid_a = chroma(pixel_at(r.compose(60_140), ax, ay));
        let mid_b = chroma(pixel_at(r.compose(60_140), bx, by));
        let mid = r.compose(60_140).data().to_vec();
        let after = r.compose(60_400).data().to_vec();
        assert!(before != mid && mid != after && before != after);
        assert!(
            mid_a > 8 && mid_a < 150,
            "A debe quedar a medio desaturar en la transición: {mid_a}"
        );
        assert!(
            mid_b > 8 && mid_b < 150,
            "B debe estar a medio colorear en la transición: {mid_b}"
        );
    }

    #[test]
    fn el_perfil_de_rockola_no_usa_la_portada_como_foto_del_artista() {
        let template = crate::embedded_template(crate::ROCKOLA_PERFIL_TEMPLATE_ID).unwrap();
        let skin = Skin::embedded_for(crate::ROCKOLA_PERFIL_TEMPLATE_ID);
        let spec = RenderSpec {
            width: 960,
            height: 540,
            fps: 30,
            crf: 20,
        };
        let look = crate::manifest_look(&template);
        let renderer = crate::renderer_from_look(
            &skin,
            &spec,
            &template,
            &LyricDoc::default(),
            30_000,
            &Meta::default(),
            None,
            &look,
            None,
            None,
            None,
            &[],
            30_000,
        )
        .expect("compositor")
        .with_rockola(
            vec![RockolaSegmentView {
                start_ms: 0,
                end_ms: 30_000,
                title: Some("Tema".into()),
                artist: Some("Artista".into()),
                album: Some("Álbum".into()),
                year: Some(2001),
                lyrics: Vec::new(),
            }],
            Vec::new(),
            vec![Some(test_png([220, 40, 40]))],
            vec![None],
            Vec::new(),
            600,
        );
        let mut r = renderer;
        let frame = r.compose(5_000);
        let photo = pixel_at(frame, 0.25 * 960.0, 0.25 * 540.0);
        assert!(
            photo[0] < 120 && chroma(photo) < 80,
            "sin foto de artista manda el fondo azul, no la portada roja: {photo:?}"
        );
    }

    #[test]
    fn todas_las_plantillas_de_rockola_componen_un_fotograma() {
        for item in crate::rockola_template_catalog() {
            let mut r = rockola_test_renderer(&item.id);
            let frame = r.compose(5_000);
            assert_eq!((frame.width(), frame.height()), (960, 540), "{}", item.id);
            assert!(frame.data().iter().any(|&v| v != 0), "{}", item.id);
        }
    }

    #[test]
    fn la_editorial_de_rockola_sincroniza_portada_letra_listado_y_pasarela() {
        let mut r = rockola_test_renderer(crate::ROCKOLA_EDITORIAL_TEMPLATE_ID);
        let (cover, lyrics, index, carousel) = editorial_regions();
        let (_slots, tile, gap) = ed_carousel_layout(carousel, 2);
        let total = 2.0 * tile + gap;
        let start_x = carousel.x + (carousel.w - total) * 0.5;
        let cy = carousel.y + ((carousel.h - tile) * 0.5).max(0.0) + tile * 0.5;
        let album_a = (start_x + tile * 0.5, cy);
        let album_b = (start_x + tile + gap + tile * 0.5, cy);
        let cover_center = (cover.x + cover.w * 0.5, cover.y + cover.h * 0.5);
        let vinyl = (cover.x + cover.w + 5.0, cover.y + cover.h * 0.5);
        let (row_h, _, _) = ed_index_metrics(index);
        let band_x = index.x - 4.0;
        let row0_y = index.y + row_h * 0.5;
        let row1_y = index.y + row_h * 1.5;

        let frame1 = r.compose(7_000).data().to_vec();
        let cover_a1 = pixel_at(r.compose(7_000), cover_center.0, cover_center.1);
        let vinyl_px = pixel_at(r.compose(7_000), vinyl.0, vinyl.1);
        let car_a1 = chroma(pixel_at(r.compose(7_000), album_a.0, album_a.1));
        let car_b1 = chroma(pixel_at(r.compose(7_000), album_b.0, album_b.1));
        assert!(
            cover_a1[0] > cover_a1[2] + 60,
            "la portada del álbum A debe verse a color: {cover_a1:?}"
        );
        assert!(
            vinyl_px.iter().copied().max().unwrap_or(255) < 110,
            "el vinilo negro debe asomar a la derecha de la portada: {vinyl_px:?}"
        );
        assert!(car_a1 > 60, "A activo a color en la pasarela: {car_a1}");
        assert!(car_b1 < 8, "B inactivo en gris en la pasarela: {car_b1}");
        let band_a1 = pixel_at(r.compose(7_000), band_x, row0_y);
        let bg_a1 = pixel_at(r.compose(7_000), band_x, row1_y);
        assert!(
            band_a1[0] as i16 - bg_a1[0] as i16 > 4,
            "la fila activa debe resaltar: {band_a1:?} vs {bg_a1:?}"
        );

        // Misma canción de otro álbum: cambia letra y fila; portada de A sigue.
        let frame2 = r.compose(37_000).data().to_vec();
        assert!(frame2 != frame1, "cambia la letra y la fila activa");
        let cover_a2 = pixel_at(r.compose(37_000), cover_center.0, cover_center.1);
        assert!((cover_a2[0] as i16 - cover_a1[0] as i16).abs() < 25);
        assert!(chroma(pixel_at(r.compose(37_000), album_a.0, album_a.1)) > 60);
        assert!(chroma(pixel_at(r.compose(37_000), album_b.0, album_b.1)) < 8);
        let band_a2 = pixel_at(r.compose(37_000), band_x, row0_y);
        let band_b2 = pixel_at(r.compose(37_000), band_x, row1_y);
        assert!(
            band_b2[0] as i16 - band_a2[0] as i16 > 4,
            "el resaltado del listado se traslada a la fila 2: {band_a2:?} vs {band_b2:?}"
        );

        // Otro álbum: portada, pasarela y letra (estado vacío) cambian.
        let cover_b = pixel_at(r.compose(67_000), cover_center.0, cover_center.1);
        assert!(
            cover_b[2] > cover_b[0] + 60,
            "la portada cambia al álbum B azul: {cover_b:?}"
        );
        assert!(chroma(pixel_at(r.compose(67_000), album_a.0, album_a.1)) < 8);
        assert!(chroma(pixel_at(r.compose(67_000), album_b.0, album_b.1)) > 60);

        let editorial = r
            .rockola
            .as_ref()
            .and_then(|st| st.editorial.as_ref())
            .expect("estado editorial");
        assert!(editorial.segments[0].lyrics.is_some());
        assert!(editorial.segments[1].lyrics.is_some());
        assert!(
            editorial.segments[2].lyrics.is_none(),
            "sin letra no se inventa texto"
        );
        assert!(editorial.empty_lyrics.is_some());

        // El centro cambia de letra entre A1 y A3 (vacío).
        let diff_region = |a: &[u8], b: &[u8]| -> usize {
            let (x0, y0) = (lyrics.x as usize, lyrics.y as usize);
            let (x1, y1) = (
                (lyrics.x + lyrics.w) as usize,
                (lyrics.y + lyrics.h) as usize,
            );
            let w = 960usize;
            let mut count = 0;
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * w + x) * 4;
                    if a[i..i + 4] != b[i..i + 4] {
                        count += 1;
                    }
                }
            }
            count
        };
        let frame3 = r.compose(67_000).data().to_vec();
        assert!(diff_region(&frame1, &frame2) > 100);
        assert!(diff_region(&frame2, &frame3) > 100);

        // La pasarela no pinta por debajo del panel derecho.
        let board_px = pixel_at(&r.board, 910.0, cy);
        let right_px = pixel_at(r.compose(7_000), 910.0, cy);
        assert_eq!(
            right_px, board_px,
            "la pasarela termina antes del panel derecho"
        );
    }

    #[test]
    fn la_editorial_de_rockola_desplaza_el_listado_si_hay_muchos_temas() {
        let segments: Vec<RockolaSegmentView> = (0..15)
            .map(|i| RockolaSegmentView {
                start_ms: i as i64 * 10_000,
                end_ms: (i + 1) as i64 * 10_000,
                title: Some(format!("Tema {}", i + 1)),
                artist: Some("Artista".into()),
                album: Some(if i < 13 { "Álbum A" } else { "Álbum B" }.into()),
                year: Some(2001),
                lyrics: vec![format!("Letra del tema {}", i + 1)],
            })
            .collect();
        let artworks = segments
            .iter()
            .map(|_| Some(test_png([120, 80, 160])))
            .collect();
        let mut r = rockola_renderer_custom(
            crate::ROCKOLA_EDITORIAL_TEMPLATE_ID,
            segments,
            Vec::new(),
            artworks,
            vec![None; 15],
            Vec::new(),
            150_000,
        );
        let (_cover, _lyrics, index, _carousel) = editorial_regions();
        let (row_h, _, _) = ed_index_metrics(index);
        let visible = ((index.h / row_h).floor() as usize).max(1);
        assert!(visible < 15, "15 temas deben superar la ventana visible");

        let x = index.x - 4.0;
        let band0 = pixel_at(r.compose(5_000), x, index.y + row_h * 0.5);
        let start = 14usize.saturating_sub(visible - 1) as f32;
        let row14_y = index.y + 14.0 * row_h - start * row_h + row_h * 0.5;
        let band14 = pixel_at(r.compose(140_400), x, row14_y);
        let bg14 = pixel_at(
            r.compose(140_400),
            x,
            index.y + 10.0 * row_h - start * row_h + row_h * 0.5,
        );
        assert!(
            band14[0] as i16 - bg14[0] as i16 > 4,
            "el tema 15 debe quedar visible y resaltado: {band14:?} vs {bg14:?}"
        );
        assert!(
            band0[0] as i16 - bg14[0] as i16 > 4,
            "la primera fila también estaba resaltada"
        );
        let before = r.compose(139_999).data().to_vec();
        let mid = r.compose(140_140).data().to_vec();
        let after = r.compose(140_400).data().to_vec();
        assert!(before != mid && mid != after && before != after);
    }

    #[test]
    fn la_editorial_de_rockola_acomoda_letras_largas_y_vacias() {
        let r = rockola_test_renderer(crate::ROCKOLA_EDITORIAL_TEMPLATE_ID);
        let lines: Vec<String> = (1..=46)
            .map(|i| {
                format!(
                    "Línea {i} de una canción con versos largos que deben envolverse sin salirse del panel central"
                )
            })
            .collect();
        let art = r
            .build_ed_lyrics_art(&lines, 499.0, 380.0)
            .expect("la letra larga debe caber");
        assert!(art.width() as f32 <= 500.0);
        assert!(art.height() as f32 <= 380.0);
        assert!(r.build_ed_lyrics_art(&[], 499.0, 380.0).is_none());
        assert!(r
            .build_ed_lyrics_art(&["   ".into(), "".into()], 499.0, 380.0)
            .is_none());
    }

    #[test]
    fn el_logo_personalizado_reemplaza_el_wordmark_de_la_plantilla() {
        let doc = doc();
        let renderer = build(&doc, 10_000)
            .with_editorial(EditorialStyle {
                logo_x: 0.5,
                logo_y: 0.5,
                ..EditorialStyle::default()
            })
            .with_editorial_logo(Some(crate::end_screen_assets::LOGO_PNG));
        let (_, rect) = renderer.wordmark.expect("debe existir el logo propio");
        assert!((rect.x + rect.w / 2.0 - 960.0).abs() < 2.0);
        assert!((rect.y + rect.h / 2.0 - 540.0).abs() < 2.0);
    }

    #[test]
    fn ocultar_el_logo_quita_el_wordmark_de_la_plantilla() {
        let doc = doc();
        let renderer = build(&doc, 10_000).with_editorial(EditorialStyle {
            show_logo: false,
            ..EditorialStyle::default()
        });
        assert!(renderer.wordmark.is_none());
    }

    #[test]
    fn el_logo_de_fabrica_obedece_escala_y_centro() {
        let doc = doc();
        let base = build(&doc, 10_000);
        let (_, _, _, base_h) = base.wordmark_box().expect("T1 tiene logo de fábrica");

        let scaled = build(&doc, 10_000).with_editorial(EditorialStyle {
            logo_scale: 1.4,
            logo_x: 0.5,
            logo_y: 0.5,
            ..EditorialStyle::default()
        });
        let (x, y, w, h) = scaled
            .wordmark_box()
            .expect("el logo de fábrica debe seguir visible");

        assert!((x + w / 2.0 - 0.5).abs() < 0.01, "centro horizontal");
        assert!((y + h / 2.0 - 0.5).abs() < 0.01, "centro vertical");
        assert!(h > base_h, "el logo debe crecer con la escala");
    }

    #[test]
    fn el_progreso_va_de_cero_a_uno() {
        let doc = doc();
        let mut r = build(&doc, 10_000);
        assert_eq!(r.progress_at(0), 0.0);
        assert!((r.progress_at(5_000) - 0.5).abs() < 1e-6);
        assert_eq!(r.progress_at(20_000), 1.0);
        r.compose(-100);
        r.compose(99_999);
    }

    #[test]
    fn detecta_el_hueco_entre_dos_renglones() {
        let mut art = Raster::new(100, 60);
        art.fill_rect(0.0, 8.0, 100.0, 12.0, [255, 255, 255, 255]);
        art.fill_rect(0.0, 38.0, 100.0, 12.0, [255, 255, 255, 255]);
        let split = super::row_split(&art).expect("debe encontrar el hueco");
        assert!((20..=37).contains(&split), "split inesperado: {split}");
    }

    #[test]
    fn extrae_el_color_dominante_de_una_imagen() {
        let mut image = Raster::new(40, 40);
        image.fill_rect(0.0, 0.0, 40.0, 40.0, [200, 30, 30, 255]);
        let color = dominant_color(&image).expect("debe extraer un color");
        assert!(color[0] > color[1] && color[0] > color[2]);
    }

    #[test]
    fn extrae_dos_acentos_cuando_la_foto_tiene_dos_tonos() {
        let mut image = Raster::new(40, 40);
        image.fill_rect(0.0, 0.0, 20.0, 40.0, [200, 30, 30, 255]);
        image.fill_rect(20.0, 0.0, 20.0, 40.0, [30, 60, 200, 255]);
        let (primary, secondary) = dominant_palette(&image).expect("debe extraer acentos");
        let (primary_hue, _, _) = rgb_to_hsv(primary[0], primary[1], primary[2]);
        let (secondary_hue, _, _) = rgb_to_hsv(secondary[0], secondary[1], secondary[2]);
        assert!(
            hue_distance(
                (primary_hue * 15.0) as usize % 15,
                (secondary_hue * 15.0) as usize % 15,
                15
            ) >= 1,
            "los dos acentos deben ser de tonos distintos"
        );
    }

    #[test]
    fn normaliza_colores_y_descarta_lo_que_no_es_un_color() {
        assert_eq!(normalize_hex("#abc").as_deref(), Some("#AABBCC"));
        assert_eq!(normalize_hex(" #112233 ").as_deref(), Some("#112233"));
        assert!(normalize_hex("rojo").is_none());
        assert!(normalize_hex("#12\" onload=\"x").is_none());
    }

    #[test]
    fn el_color_manual_solo_manda_en_el_modo_manual() {
        let manual = GradientStyle {
            palette: "manual".into(),
            color: Some("#112233".into()),
            glow: Some("#445566".into()),
            ..GradientStyle::default()
        };
        assert_eq!(
            gradient_colors(&manual, None),
            ("#112233".into(), "#445566".into())
        );

        let preset = GradientStyle {
            palette: "azul".into(),
            color: Some("#112233".into()),
            ..GradientStyle::default()
        };
        let (top, glow) = gradient_colors(&preset, None);
        assert_eq!(top, "#0B1D3A");
        assert_eq!(glow, "#3B82F6");
    }

    #[test]
    fn el_editorial_tiene_nueve_variaciones_y_la_referencia_es_la_ultima() {
        assert_eq!(EDITORIAL_PALETTES.len(), 9);
        let reference = editorial_palette("referencia");
        assert_eq!(reference.background, "#E9713D");
        assert_eq!(reference.support, "#F6F6F6");
        assert_eq!(reference.accent, "#101010");
    }

    #[test]
    fn la_fila_editorial_deja_titulo_y_artista_fuera() {
        let items = editorial_metadata(&meta_completa(), FichaLevel::Full);
        assert_eq!(
            items,
            vec![
                ("SENTIMIENTOS".to_string(), 600, 0, MetaField::Album),
                ("INFOPESA".to_string(), 500, 1, MetaField::Label),
                ("1982".to_string(), 500, 2, MetaField::Year)
            ]
        );
        assert!(!items.iter().any(|(item, _, _, _)| item == "GRUPO CELESTE"));
        assert!(!items.iter().any(|(item, _, _, _)| item == "LOS OBREROS"));
    }

    #[test]
    fn la_tinta_editorial_contrasta_con_el_fondo_y_el_panel() {
        let reference = EditorialStyle::default();
        assert_eq!(reference.ink_on_background(), "#101010");
        assert_eq!(reference.ink_on_support(), "#101010");

        let night = EditorialStyle {
            background: "#13284A".into(),
            support: "#A8C8EA".into(),
            accent: "#FFC61A".into(),
            ..EditorialStyle::default()
        };
        assert_eq!(night.ink_on_background(), "#A8C8EA");
        assert_eq!(night.ink_on_support(), "#13284A");
    }

    #[test]
    fn una_linea_de_un_renglon_no_tiene_hueco() {
        let mut art = Raster::new(100, 60);
        art.fill_rect(0.0, 20.0, 100.0, 20.0, [255, 255, 255, 255]);
        assert!(super::row_split(&art).is_none());
    }

    #[test]
    fn mover_el_logo_cambia_su_region_en_memoria() {
        let doc = doc();
        let mut r = build(&doc, 10_000).with_editorial(EditorialStyle {
            logo_x: 0.9,
            logo_y: 0.1,
            ..EditorialStyle::default()
        });
        assert!(r.move_wordmark(0.2, 0.8));
        let (x, y, w, h) = r.wordmark_box().expect("sigue teniendo logo");
        assert!((x + w / 2.0 - 0.2).abs() < 0.01);
        assert!((y + h / 2.0 - 0.8).abs() < 0.01);
        r.compose(1_000);
    }

    #[test]
    fn el_logo_oficial_de_editorial_v_se_puede_mover() {
        let template = crate::embedded_template("EDITORIAL_V").expect("debe existir");
        let skin = Skin::embedded_for("EDITORIAL_V");
        let doc = doc();
        let mut r = Renderer::new(
            skin.fonts(),
            RenderSpec {
                width: 1080,
                height: 1920,
                fps: 30,
                crf: 20,
            },
            &template,
            &doc,
            10_000,
            &skin,
        )
        .expect("el compositor debe construirse")
        .with_editorial(EditorialStyle {
            logo_x: 0.11,
            logo_y: 0.08,
            ..EditorialStyle::default()
        })
        .with_editorial_logo(Some(crate::end_screen_assets::LOGO_PNG));

        assert!(r.wordmark_box().is_some(), "falta el logo editorial");
        assert!(r.move_wordmark(0.5, 0.5));
        let (x, y, w, h) = r.wordmark_box().expect("sigue visible");
        assert!((x + w / 2.0 - 0.5).abs() < 0.01);
        assert!((y + h / 2.0 - 0.5).abs() < 0.01);
    }

    #[test]
    fn todas_las_plantillas_componen_y_ubican_su_logo() {
        for entry in crate::template_catalog() {
            let template = crate::embedded_template(&entry.id).expect("la plantilla existe");
            let skin = Skin::embedded_for(&entry.id);
            let height = (320 * template.format.height / template.format.width).max(1);
            let spec = RenderSpec {
                width: 320,
                height,
                fps: 30,
                crf: 20,
            };
            let mut renderer = Renderer::new(skin.fonts(), spec, &template, &doc(), 10_000, &skin)
                .expect("el compositor debe construirse")
                .with_editorial(crate::manifest_look(&template).editorial)
                .with_media(&meta_completa(), None, None);

            let box_ = renderer.wordmark_box();
            assert_eq!(
                box_.is_some(),
                entry.has_logo,
                "{}: logo presente/ausente inesperado",
                entry.id
            );
            if let Some((x, y, w, h)) = box_ {
                assert!(
                    x >= 0.0 && y >= 0.0 && x + w <= 1.0001 && y + h <= 1.0001,
                    "{}: el logo se sale del cuadro",
                    entry.id
                );
            }
            renderer.compose(1_000);
        }
    }

    #[test]
    fn el_texto_de_la_barra_cinematografica_se_rasteriza() {
        let doc = doc();
        let mut r = build(&doc, 10_000);
        assert!(r.cinematic_text("0:31").is_some());
    }

    #[test]
    fn compone_con_y_sin_letra_activa() {
        let doc = doc();
        let mut r = build(&doc, 10_000);

        let empty = r.compose(200).data().to_vec();
        let with_text = r.compose(2_000).data().to_vec();
        assert_eq!(empty.len(), with_text.len());
        assert_ne!(empty, with_text, "la línea debería cambiar el cuadro");
    }

    #[test]
    fn el_anterior_no_duplica_el_activo() {
        let doc = lrc::parse("[00:01.00] Uno\n[00:04.00] Dos\n[00:07.00] Tres\n");
        let renderer = build(&doc, 10_000);

        let active = doc.active_at(5_000).expect("debe haber activo").clone();
        assert_eq!(active.text, "Dos");

        let previous = renderer.previous_of(&active).expect("debe haber anterior");
        assert_eq!(previous.text, "Uno");
    }

    #[test]
    fn el_mismo_fotograma_da_los_mismos_bytes() {
        let doc = doc();
        let mut renderer = build(&doc, 10_000);

        let first = renderer.compose(5_000).data().to_vec();
        let second = renderer.compose(5_000).data().to_vec();
        assert_eq!(first, second);
    }

    #[test]
    fn compone_hueco_y_cierre_sin_panico() {
        let doc =
            lrc::parse("[00:01.00] Uno\n[00:02.00] Dos\n[00:03.00] Tres\n[00:20.00] Cuatro\n");
        let mut r = build(&doc, 40_000).with_bpm(Some(104));

        // Hueco entre 3 s y 20 s.
        r.compose(10_000);
        // Cola: última línea en 20 s.
        r.compose(25_000);
        // Cierre: últimos 8 s.
        r.compose(36_000);
    }

    #[test]
    fn la_linea_activa_se_rasteriza_sin_rotaciones_ni_saltos() {
        let spans = word_spans("ATRÉVETE A SER DISTINTO", 100.0);
        assert_eq!(spans, "ATRÉVETE A SER DISTINTO");
        assert!(!spans.contains("rotate"));
        assert!(!spans.contains("dy="));
    }

    #[test]
    fn el_cierre_se_compone_en_todas_las_familias() {
        for id in ["LYRICS_H_DER", "EDITORIAL_V", "DISCOGRAFIA_H"] {
            let template = crate::embedded_template(id).expect("plantilla embebida");
            let skin = Skin::embedded_for(id);
            let spec = if template.format.width >= template.format.height {
                RenderSpec::default()
            } else {
                RenderSpec::vertical()
            };
            let renderer = Renderer::new(skin.fonts(), spec, &template, &doc(), 10_000, &skin)
                .expect("compositor")
                .with_media(&meta_completa(), None, None)
                .with_end_screen(
                    EndScreenStyle {
                        enabled: true,
                        ..EndScreenStyle::default()
                    },
                    0,
                );
            assert!(
                renderer.end_screen_art.is_some(),
                "{id} debe tener pantalla final"
            );
        }
    }

    #[test]
    fn el_mensaje_del_cierre_se_parte_en_lineas() {
        let lines = wrap_end_text("Mira el video completo con letra en el canal", 18);
        assert!(lines.len() >= 2);
        assert!(lines.iter().all(|line| line.chars().count() <= 18));
    }

    #[test]
    fn escapa_xml() {
        assert_eq!(escape_xml("A & B < C"), "A &amp; B &lt; C");
    }

    fn meta_completa() -> Meta {
        Meta {
            title: Some("Los obreros".into()),
            artist: Some("Grupo Celeste".into()),
            album: Some("Sentimientos".into()),
            year: Some(1982),
            label: Some("Infopesa".into()),
            catalog: Some("INF-208304".into()),
            bpm: Some(107),
        }
    }

    #[test]
    fn la_ficha_completa_lleva_cuatro_filas() {
        let rows = ficha_rows(&meta_completa(), FichaLevel::Full);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].segments[0].text, "GRUPO CELESTE");
        assert_eq!(rows[1].segments[0].text, "LOS OBREROS");
        assert_eq!(rows[2].segments[0].text, "SENTIMIENTOS");
        let details = rows[3]
            .segments
            .iter()
            .map(|segment| segment.text.as_str())
            .collect::<Vec<_>>()
            .join(" · ");
        assert_eq!(details, "Infopesa · 1982");
    }

    #[test]
    fn la_ficha_minimal_solo_lleva_artista_y_titulo() {
        let rows = ficha_rows(&meta_completa(), FichaLevel::Minimal);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].segments[0].text, "GRUPO CELESTE");
        assert_eq!(rows[1].segments[0].text, "LOS OBREROS");
    }

    #[test]
    fn la_ficha_oculta_no_dibuja_nada() {
        assert!(ficha_rows(&meta_completa(), FichaLevel::Hidden).is_empty());
    }

    #[test]
    fn la_ficha_omite_los_campos_vacios() {
        let meta = Meta {
            artist: Some("  ".into()),
            ..Meta::default()
        };
        assert!(ficha_rows(&meta, FichaLevel::Full).is_empty());

        let meta = Meta {
            artist: Some("Solista".into()),
            ..Meta::default()
        };
        let rows = ficha_rows(&meta, FichaLevel::Full);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].segments[0].text, "SOLISTA");
    }

    fn renderer_con_ajustes(overrides: MetaOverrides) -> Renderer {
        let skin = Skin::embedded_for("LYRICS_H_DER");
        let doc = lrc::parse("[00:01.00] Uno\n");
        Renderer::new(
            skin.fonts(),
            RenderSpec::default(),
            &template(),
            &doc,
            10_000,
            &skin,
        )
        .expect("el compositor debe construirse")
        .with_meta_overrides(overrides)
    }

    #[test]
    fn el_color_por_campo_se_aplica_a_la_ficha() {
        let mut overrides = MetaOverrides::new();
        overrides.insert(
            MetaField::Album,
            MetaOverride {
                color: Some("#FF0000".into()),
            },
        );
        let renderer = renderer_con_ajustes(overrides);
        let row = FichaRow {
            segments: vec![FichaSegment {
                text: "ÁLBUM".into(),
                color: "#B8B2A4",
                field: MetaField::Album,
            }],
            kind: FichaRowKind::Album,
        };
        let svg = renderer.meta_row_svg(
            &row,
            0.0,
            20.0,
            &MetaTextStyle {
                anchor: "start",
                font: "Sniglet",
                weight: 800,
                size: 20.0,
                spacing: 0.5,
            },
        );
        assert!(svg.contains("fill=\"#FF0000\""), "{svg}");
        assert!(!svg.contains("dx="), "{svg}");
        assert!(!svg.contains("dy="), "{svg}");
    }

    #[test]
    fn sello_y_anio_conservan_colores_independientes() {
        let mut overrides = MetaOverrides::new();
        overrides.insert(
            MetaField::Label,
            MetaOverride {
                color: Some("#00FF00".into()),
            },
        );
        overrides.insert(
            MetaField::Year,
            MetaOverride {
                color: Some("#0000FF".into()),
            },
        );
        let renderer = renderer_con_ajustes(overrides);
        let row = FichaRow {
            segments: vec![
                FichaSegment {
                    text: "SELLO".into(),
                    color: "#7E7A72",
                    field: MetaField::Label,
                },
                FichaSegment {
                    text: "1982".into(),
                    color: "#7E7A72",
                    field: MetaField::Year,
                },
            ],
            kind: FichaRowKind::Details,
        };
        let svg = renderer.meta_row_svg(
            &row,
            0.0,
            20.0,
            &MetaTextStyle {
                anchor: "start",
                font: "Sniglet",
                weight: 800,
                size: 20.0,
                spacing: 0.5,
            },
        );
        assert!(svg.contains("fill=\"#00FF00\""), "{svg}");
        assert!(svg.contains("fill=\"#0000FF\""), "{svg}");
        assert!(svg.contains("> · </tspan>"), "{svg}");
    }

    #[test]
    fn sin_ajustes_la_ficha_usa_el_color_de_la_plantilla() {
        let renderer = renderer_con_ajustes(MetaOverrides::new());
        let row = FichaRow {
            segments: vec![FichaSegment {
                text: "ÁLBUM".into(),
                color: "#B8B2A4",
                field: MetaField::Album,
            }],
            kind: FichaRowKind::Album,
        };
        let svg = renderer.meta_row_svg(
            &row,
            0.0,
            20.0,
            &MetaTextStyle {
                anchor: "start",
                font: "Sniglet",
                weight: 800,
                size: 20.0,
                spacing: 0.5,
            },
        );
        assert!(svg.contains("fill=\"#B8B2A4\""), "{svg}");
        assert!(!svg.contains("dx="), "{svg}");
        assert!(!svg.contains("dy="), "{svg}");
    }

    #[test]
    fn el_reloj_formatea_minutos_y_segundos() {
        assert_eq!(clock(0), "0:00");
        assert_eq!(clock(65_000), "1:05");
        assert_eq!(clock(217_860), "3:37");
    }

    #[test]
    fn la_linea_larga_se_ajusta_al_ancho() {
        let doc = doc();
        let mut r = build(&doc, 10_000);
        let line = r
            .line_art(
                "Cuando por la mañana se oye un lamento muy largo de verdad",
                Variant::Active,
                124.0,
            )
            .expect("debe rasterizar");
        assert!(line.raster.width() as f32 <= r.lyric.w + 1.0);
    }

    #[test]
    fn vertical_no_desborda_tamano_de_letra() {
        let raw = include_str!("../../../../templates/LYRICS_V/manifest.json");
        let template: Template =
            serde_json::from_str(raw).expect("el manifiesto Gradiente vertical debe ser válido");
        let skin = Skin::embedded_for("LYRICS_V");
        let doc = doc();
        let mut r = Renderer::new(
            skin.fonts(),
            RenderSpec::vertical(),
            &template,
            &doc,
            10_000,
            &skin,
        )
        .expect("el compositor T3 debe construirse")
        .with_media(&meta_completa(), None, None);

        assert!(r.active_size() <= r.lyric.h * 0.25 + 0.1);
        let frame = r.compose(1_500);
        assert_eq!((frame.width(), frame.height()), (1080, 1920));
    }

    #[test]
    fn el_track_editorial_muestra_titulo_y_artista() {
        let raw = include_str!("../../../../templates/EDITORIAL_H/manifest.json");
        let template: Template =
            serde_json::from_str(raw).expect("el manifiesto Editorial debe ser válido");
        let skin = Skin::embedded_for("EDITORIAL_H");
        let r = Renderer::new(
            skin.fonts(),
            RenderSpec::default(),
            &template,
            &doc(),
            10_000,
            &skin,
        )
        .expect("el compositor Editorial debe construirse")
        .with_media(&meta_completa(), None, None);
        let track = r.track.expect("debe existir el bloque de pista");
        assert!(track.title.is_some(), "debe rasterizar el título");
        assert!(track.artist.is_some(), "debe rasterizar el artista");
    }

    #[test]
    fn el_tamano_del_titulo_editorial_es_independiente() {
        let raw = include_str!("../../../../templates/EDITORIAL_H/manifest.json");
        let template: Template =
            serde_json::from_str(raw).expect("el manifiesto Editorial debe ser válido");
        let height = |scale: f32| {
            let skin = Skin::embedded_for("EDITORIAL_H");
            let renderer = Renderer::new(
                skin.fonts(),
                RenderSpec::default(),
                &template,
                &doc(),
                10_000,
                &skin,
            )
            .expect("el compositor Editorial debe construirse")
            .with_editorial(EditorialStyle {
                title_scale: scale,
                ..EditorialStyle::default()
            })
            .with_media(&meta_completa(), None, None);
            renderer
                .track
                .expect("debe existir la pista")
                .title
                .expect("debe existir el título")
                .height()
        };
        assert!(height(1.4) > height(0.8), "el título debe escalar solo");
    }

    #[test]
    fn el_texto_de_la_foto_puede_ser_independiente_del_artista() {
        let raw = include_str!("../../../../templates/EDITORIAL_H/manifest.json");
        let template: Template =
            serde_json::from_str(raw).expect("el manifiesto Editorial debe ser válido");
        let skin = Skin::embedded_for("EDITORIAL_H");
        let mut meta = meta_completa();
        meta.artist = None;
        let r = Renderer::new(
            skin.fonts(),
            RenderSpec::default(),
            &template,
            &doc(),
            10_000,
            &skin,
        )
        .expect("el compositor Editorial debe construirse")
        .with_editorial(EditorialStyle {
            photo_text: Some("Cantante".into()),
            show_artist: true,
            ..EditorialStyle::default()
        })
        .with_media(&meta, None, None);
        assert!(
            r.artist.is_some(),
            "el texto propio debe dibujarse aunque falte el artista"
        );
    }

    #[test]
    fn el_color_del_texto_sobre_la_foto_es_independiente_del_artista() {
        let raw = include_str!("../../../../templates/EDITORIAL_H/manifest.json");
        let template: Template =
            serde_json::from_str(raw).expect("el manifiesto Editorial debe ser válido");
        let skin = Skin::embedded_for("EDITORIAL_H");
        let build = |photo_color: Option<&str>, artist_override: Option<&str>| {
            let mut overrides = MetaOverrides::new();
            if let Some(color) = artist_override {
                overrides.insert(
                    MetaField::Artist,
                    MetaOverride {
                        color: Some(color.into()),
                    },
                );
            }
            Renderer::new(
                skin.fonts(),
                RenderSpec::default(),
                &template,
                &doc(),
                10_000,
                &skin,
            )
            .expect("el compositor Editorial debe construirse")
            .with_editorial(EditorialStyle {
                photo_text: Some("Cantante".into()),
                photo_text_color: photo_color.map(str::to_string),
                ..EditorialStyle::default()
            })
            .with_meta_overrides(overrides)
            .with_media(&meta_completa(), None, None)
            .artist
            .expect("debe dibujar el texto")
            .0
        };
        let base = build(None, None);
        let with_artist_override = build(None, Some("#00FF00"));
        assert_eq!(
            base.data(),
            with_artist_override.data(),
            "el color del artista no debe cambiar el texto sobre la foto"
        );
        let custom = build(Some("#FF0000"), Some("#00FF00"));
        assert!(
            custom
                .data()
                .chunks_exact(4)
                .any(|px| px[3] == 255 && px[0] == 255 && px[1] == 0 && px[2] == 0),
            "el color propio del texto sobre la foto debe pintarlo"
        );
        assert_ne!(custom.data(), base.data());
    }

    #[test]
    fn el_texto_sobre_la_foto_funciona_en_plantillas_no_editoriales() {
        let raw = include_str!("../../../../templates/LYRICS_V/manifest.json");
        let template: Template =
            serde_json::from_str(raw).expect("el manifiesto de Gradiente debe ser válido");
        let skin = Skin::embedded_for("LYRICS_V");
        let build = |enabled: bool, offset_x: f32, offset_y: f32| {
            Renderer::new(
                skin.fonts(),
                RenderSpec::vertical(),
                &template,
                &doc(),
                10_000,
                &skin,
            )
            .expect("el compositor Gradiente debe construirse")
            .with_lyric_font(crate::resolve_lyric_font(Some("sora")))
            .with_editorial(EditorialStyle {
                photo_text_enabled: enabled,
                photo_text_offset_x: offset_x,
                photo_text_offset_y: offset_y,
                ..EditorialStyle::default()
            })
            .with_media(&meta_completa(), None, None)
        };
        let base = build(true, 0.0, 0.0);
        assert!(
            base.artwork_region.is_some(),
            "la plantilla debe tener foto"
        );
        let base_artist = base.artist.expect("debe dibujar el texto");
        let moved = build(true, 0.5, 0.2).artist.expect("debe dibujar el texto");
        assert!(moved.1.x > base_artist.1.x);
        assert!(moved.1.y > base_artist.1.y);
        assert!(build(false, 0.0, 0.0).artist.is_none());
    }

    #[test]
    fn una_portada_transparente_muestra_el_fondo_de_la_plantilla() {
        let mut art = Raster::new(40, 40);
        for px in art.pixmap.data_mut().chunks_exact_mut(4) {
            px.copy_from_slice(&[255, 255, 255, 0]);
        }
        art.fill_rect(16.0, 16.0, 8.0, 8.0, [255, 0, 0, 255]);
        let png = art.pixmap.encode_png().expect("png de prueba");

        let raw = include_str!("../../../../templates/EDITORIAL_H/manifest.json");
        let template: Template =
            serde_json::from_str(raw).expect("el manifiesto Editorial debe ser válido");
        let skin = Skin::embedded_for("EDITORIAL_H");
        let mut r = Renderer::new(
            skin.fonts(),
            RenderSpec::default(),
            &template,
            &doc(),
            10_000,
            &skin,
        )
        .expect("el compositor Editorial debe construirse")
        .with_editorial(EditorialStyle {
            background: "#101010".into(),
            support: "#00FF00".into(),
            accent: "#FFFFFF".into(),
            show_artist: false,
            photo_text_enabled: false,
            photo_text: None,
            photo_text_color: None,
            photo_text_offset_x: 0.0,
            photo_text_offset_y: 0.0,
            show_cover: false,
            cover_scale: 1.0,
            cover_x: 0.4375,
            cover_y: 0.2475,
            show_logo: false,
            logo_scale: 1.0,
            logo_x: 0.11,
            logo_y: 0.08,
            lyric_offset: 0.0,
            title_scale: 1.0,
            artist_scale: 1.0,
            timeline_scale: 1.0,
            meta_scales: [1.0; 3],
            meta_group_scale: 1.0,
        })
        .with_media(&meta_completa(), Some(&png), None);

        let region = r.artwork_region.expect("región artwork");
        let frame = r.compose(1_500);
        let sample = |x: f32, y: f32| {
            let xi = x as u32;
            let yi = y as u32;
            let i = ((yi * frame.width() + xi) * 4) as usize;
            [
                frame.data()[i],
                frame.data()[i + 1],
                frame.data()[i + 2],
                frame.data()[i + 3],
            ]
        };
        assert_eq!(
            sample(region.x + 4.0, region.y + 4.0),
            [0, 255, 0, 255],
            "el alfa debe dejar ver el apoyo de la plantilla, no un fondo blanco"
        );
        assert_eq!(
            sample(region.x + region.w / 2.0, region.y + region.h / 2.0),
            [255, 0, 0, 255],
            "el sujeto opaco debe conservarse"
        );
    }
}
