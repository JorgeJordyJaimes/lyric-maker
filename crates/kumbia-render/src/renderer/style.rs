//! Tipos de presentación y estilos del motor.

use std::collections::BTreeMap;

use kumbia_core::TextAlign;
use serde::{Deserialize, Serialize};

use super::color::{luminance, mix_rgb, parse_hex_color, rgb_hex};

/// Cómo avanza el resaltado sobre la línea activa.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HighlightMode {
    /// Barrido continuo de izquierda a derecha por toda la línea.
    #[default]
    Wipe,
    /// La línea entera aparece resaltada sin animación.
    Full,
    /// La palabra en turno se resalta completa, en orden de lectura.
    Word,
}

impl HighlightMode {
    pub fn parse(value: &str) -> Self {
        match value {
            "full" => Self::Full,
            "word" => Self::Word,
            _ => Self::Wipe,
        }
    }

    pub fn is_animated(self) -> bool {
        !matches!(self, Self::Full)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LyricStyle {
    /// Relleno en degradado, sombra de color y contorno grueso.
    Gradient,
    /// Color plano, el más legible.
    Solid,
    /// Halo ancho detrás y relleno claro.
    Neon,
    /// Sombra dura desplazada, tipo imprenta.
    Shadow,
}

/// Trazo que subraya la línea activa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Underline {
    /// Pincelada irregular.
    Brush,
    /// Línea recta fina.
    Thin,
    /// Sin subrayado.
    None,
}

/// Paleta del degradado y del contorno.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub id: &'static str,
    pub label: &'static str,
    pub a: &'static str,
    pub b: &'static str,
    pub c: &'static str,
    pub ink: &'static str,
}

/// Paletas disponibles. La primera es la del canal.
pub const PALETTES: &[Palette] = &[
    Palette {
        id: "chicha",
        label: "Chicha",
        a: "#FFF6E5",
        b: "#F5E663",
        c: "#E8326E",
        ink: "#08211F",
    },
    Palette {
        id: "fuego",
        label: "Fuego",
        a: "#FFF1C9",
        b: "#FF9F1C",
        c: "#D7263D",
        ink: "#2B0A0A",
    },
    Palette {
        id: "lima",
        label: "Lima",
        a: "#F2FFD9",
        b: "#C6F24B",
        c: "#00B3A4",
        ink: "#06211C",
    },
    Palette {
        id: "oceano",
        label: "Océano",
        a: "#E6FBFF",
        b: "#4CC9F0",
        c: "#4361EE",
        ink: "#06122E",
    },
    Palette {
        id: "violeta",
        label: "Violeta",
        a: "#FFE9F3",
        b: "#F72585",
        c: "#7B2CBF",
        ink: "#1B0A2A",
    },
    Palette {
        id: "dorado",
        label: "Dorado",
        a: "#FFF8E1",
        b: "#FFC300",
        c: "#B8860B",
        ink: "#2A1F00",
    },
    Palette {
        id: "cine",
        label: "Cine",
        a: "#FFFFFF",
        b: "#F3EEFF",
        c: "#A78BFA",
        ink: "#07060D",
    },
];

/// Cómo se ve la línea activa: estilo, paleta y subrayado.
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub style: LyricStyle,
    pub palette: &'static Palette,
    pub underline: Underline,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            style: LyricStyle::Gradient,
            palette: &PALETTES[0],
            underline: Underline::Brush,
        }
    }
}

impl Look {
    /// Construye la apariencia desde los identificadores de los parámetros.
    pub fn from_ids(style: &str, palette: &str, underline: &str) -> Self {
        let style = match style {
            "solid" => LyricStyle::Solid,
            "neon" => LyricStyle::Neon,
            "shadow" => LyricStyle::Shadow,
            _ => LyricStyle::Gradient,
        };
        let palette = PALETTES
            .iter()
            .find(|p| p.id == palette)
            .unwrap_or(&PALETTES[0]);
        let underline = match underline {
            "thin" => Underline::Thin,
            "none" => Underline::None,
            _ => Underline::Brush,
        };
        Self {
            style,
            palette,
            underline,
        }
    }
}

/// Dirección del degradado de fondo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GradientDirection {
    /// De la esquina superior izquierda al pie derecho (la de siempre).
    #[default]
    Diagonal,
    /// De arriba abajo.
    Vertical,
    /// De izquierda a derecha.
    Horizontal,
    /// De la esquina superior derecha al pie izquierdo.
    DiagonalInverse,
}

impl GradientDirection {
    pub fn parse(value: &str) -> Self {
        match value {
            "vertical" => Self::Vertical,
            "horizontal" => Self::Horizontal,
            "diagonal_inv" => Self::DiagonalInverse,
            _ => Self::Diagonal,
        }
    }

    /// Extremos del `linearGradient` en coordenadas relativas.
    pub(super) fn vector(self) -> (f32, f32, f32, f32) {
        match self {
            Self::Diagonal => (0.0, 0.0, 0.65, 1.0),
            Self::Vertical => (0.0, 0.0, 0.0, 1.0),
            Self::Horizontal => (0.0, 0.0, 1.0, 0.0),
            Self::DiagonalInverse => (1.0, 0.0, 0.0, 1.0),
        }
    }
}

/// Fondo degradado derivado de la foto o de colores elegidos a mano.
#[derive(Debug, Clone, PartialEq)]
pub struct GradientStyle {
    /// `auto` extrae los colores de la portada; el resto son presets.
    pub palette: String,
    /// Color primario manual; gana sobre el preset y la extracción.
    pub color: Option<String>,
    /// Color del resplandor manual.
    pub glow: Option<String>,
    /// 0.15 (casi negro) a 1.0 (muy presente).
    pub intensity: f32,
    pub direction: GradientDirection,
}

impl Default for GradientStyle {
    fn default() -> Self {
        Self {
            palette: "auto".into(),
            color: None,
            glow: None,
            intensity: 0.6,
            direction: GradientDirection::Diagonal,
        }
    }
}

/// Cómo ocupa la portada su región.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ArtworkFit {
    /// Llena la región y recorta el excedente.
    #[default]
    Cover,
    /// Muestra la imagen completa y deja aire a los lados.
    Contain,
}

impl ArtworkFit {
    pub fn parse(value: Option<&str>) -> Self {
        match value {
            Some("contain") => Self::Contain,
            _ => Self::Cover,
        }
    }
}

/// Campo de metadato cuyo color puede cambiarse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetaField {
    Artist,
    Title,
    Album,
    Year,
    Label,
}

impl MetaField {
    pub const ALL: [MetaField; 5] = [
        Self::Artist,
        Self::Title,
        Self::Album,
        Self::Year,
        Self::Label,
    ];
}

/// Color manual opcional de un campo. La posición se mueve siempre en grupo.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MetaOverride {
    /// `None` usa el color propio de la plantilla.
    #[serde(default)]
    pub color: Option<String>,
}

/// Ajustes por campo de metadato.
pub type MetaOverrides = BTreeMap<MetaField, MetaOverride>;

/// Familia visual del raíl instrumental.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstrumentalStyle {
    Chicha,
    Cinematic,
    Editorial,
    Glossy,
}

impl InstrumentalStyle {
    /// Deriva la variante del contrato de familia, con fallback por fondo.
    pub fn for_template(template: &kumbia_core::Template) -> Self {
        match crate::templates::resolve_family(template).as_str() {
            "lyrics" => Self::Cinematic,
            "editorial" => Self::Editorial,
            "discografia" => Self::Glossy,
            _ if template.glossy => Self::Glossy,
            _ if template.backdrop == kumbia_core::BackdropMode::Editorial => Self::Editorial,
            _ => Self::Chicha,
        }
    }
}

/// Grosor visual de la letra.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LyricWeight {
    #[default]
    Normal,
    Regular,
    Medium,
    Semibold,
    Bold,
    Extrabold,
    Black,
}

impl LyricWeight {
    pub fn parse(value: &str) -> Self {
        match value {
            "regular" => Self::Regular,
            "medium" => Self::Medium,
            "semibold" => Self::Semibold,
            "bold" => Self::Bold,
            "extrabold" => Self::Extrabold,
            "black" => Self::Black,
            _ => Self::Normal,
        }
    }

    /// Peso que se declara al motor tipográfico. `normal` conserva el peso real
    /// de la fuente (Sniglet es 800), así las plantillas viejas no cambian.
    /// Las fuentes de una sola cara completan el peso con el refuerzo de abajo.
    pub(super) fn numeric(self, base: u16) -> u16 {
        match self {
            Self::Normal => base,
            Self::Regular => 400,
            Self::Medium => base.max(500),
            Self::Semibold => base.max(600),
            Self::Bold => base.max(700),
            Self::Extrabold => base.max(800),
            Self::Black => base.max(900),
        }
    }

    /// Refuerzo de glifo, en fracción del tamaño de letra. Sin él, una fuente
    /// de una sola cara ignoraría el peso elegido.
    pub(super) fn faux(self) -> f32 {
        match self {
            Self::Normal => 0.0,
            Self::Regular => 0.0,
            Self::Medium => 0.008,
            Self::Semibold => 0.016,
            Self::Bold => 0.032,
            Self::Extrabold => 0.046,
            Self::Black => 0.060,
        }
    }
}

/// Cómo se compone el bloque de letra dentro de su región.
#[derive(Debug, Clone, PartialEq)]
pub struct LyricLayout {
    /// Multiplicador del tamaño base (0.6–1.6).
    pub scale: f32,
    pub weight: LyricWeight,
    /// Color manual de la letra activa; `None` usa la paleta del estilo.
    pub color: Option<String>,
    /// Color manual de la letra siguiente/anterior; `None` conserva el gris de fábrica.
    pub next_color: Option<String>,
    pub align: TextAlign,
    /// Multiplicador del interlineado dentro de una línea partida.
    pub line_height: f32,
    /// Bloques simultáneos: 1 = activa; 2 = activa y siguiente; 3 = anterior, activa y siguiente.
    pub lines: u8,
    /// Multiplicador del aire entre bloques.
    pub gap: f32,
    /// Espaciado entre caracteres, en píxeles del tamaño de salida.
    pub tracking: f32,
}

impl Default for LyricLayout {
    fn default() -> Self {
        Self {
            scale: 1.0,
            weight: LyricWeight::Normal,
            color: None,
            next_color: None,
            align: TextAlign::Center,
            line_height: 1.0,
            lines: 3,
            gap: 1.0,
            tracking: -1.0,
        }
    }
}

/// Una variación de color de la familia Editorial.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EditorialPalette {
    pub id: &'static str,
    pub name: &'static str,
    pub background: &'static str,
    pub support: &'static str,
    pub accent: &'static str,
}

/// Nueve combinaciones de la familia Editorial. La última reproduce la
/// referencia; las demás son variaciones con la misma estructura.
pub const EDITORIAL_PALETTES: &[EditorialPalette] = &[
    EditorialPalette {
        id: "variacion_1",
        name: "Verde y rosa",
        background: "#0F3B2F",
        support: "#A7DCC5",
        accent: "#FF2E8B",
    },
    EditorialPalette {
        id: "variacion_2",
        name: "Crema y azul",
        background: "#EAE0CD",
        support: "#3D2318",
        accent: "#1F4FFF",
    },
    EditorialPalette {
        id: "variacion_3",
        name: "Azul y amarillo",
        background: "#13284A",
        support: "#A8C8EA",
        accent: "#FFC61A",
    },
    EditorialPalette {
        id: "variacion_4",
        name: "Agua y limón",
        background: "#4D8F8D",
        support: "#FEF0EC",
        accent: "#E5E460",
    },
    EditorialPalette {
        id: "variacion_5",
        name: "Grafito y fresa",
        background: "#2B2E33",
        support: "#E6D6BC",
        accent: "#D93A6E",
    },
    EditorialPalette {
        id: "variacion_6",
        name: "Lima y carmín",
        background: "#D6E18D",
        support: "#2F3E4E",
        accent: "#D9143F",
    },
    EditorialPalette {
        id: "variacion_7",
        name: "Noche y cobre",
        background: "#121037",
        support: "#DAEBF3",
        accent: "#D07B47",
    },
    EditorialPalette {
        id: "variacion_8",
        name: "Marino y jade",
        background: "#141B3A",
        support: "#D9A21B",
        accent: "#3DDC97",
    },
    EditorialPalette {
        id: "referencia",
        name: "Naranja original",
        background: "#E9713D",
        support: "#F6F6F6",
        accent: "#101010",
    },
];

/// Devuelve una variación por identificador; la última es el respaldo.
pub fn editorial_palette(id: &str) -> &'static EditorialPalette {
    EDITORIAL_PALETTES
        .iter()
        .find(|p| p.id == id)
        .unwrap_or(&EDITORIAL_PALETTES[EDITORIAL_PALETTES.len() - 1])
}

/// Catálogo de variaciones editoriales para la interfaz.
pub fn editorial_palettes() -> &'static [EditorialPalette] {
    EDITORIAL_PALETTES
}

/// Colores y opciones de la familia Editorial.
#[derive(Debug, Clone, PartialEq)]
pub struct EditorialStyle {
    pub background: String,
    pub support: String,
    pub accent: String,
    /// Nombre del artista sobre el panel de la foto.
    pub show_artist: bool,
    /// Activa el texto sobre la foto en plantillas que no son Editorial.
    pub photo_text_enabled: bool,
    /// Texto propio sobre la foto; vacío usa el artista.
    pub photo_text: Option<String>,
    /// Color manual del texto sobre la foto; `None` usa el de la plantilla.
    pub photo_text_color: Option<String>,
    /// Desplazamiento horizontal del texto sobre la foto.
    pub photo_text_offset_x: f32,
    /// Desplazamiento vertical del texto sobre la foto.
    pub photo_text_offset_y: f32,
    /// Imagen editorial en la zona superior.
    pub show_cover: bool,
    /// Multiplicador de la imagen dentro de su región, sin cambiar su forma.
    pub cover_scale: f32,
    /// Centro horizontal de la imagen editorial, en fracción del ancho.
    pub cover_x: f32,
    /// Centro vertical de la imagen editorial, en fracción del alto.
    pub cover_y: f32,
    /// Logotipo superior.
    pub show_logo: bool,
    /// Multiplicador del logotipo.
    pub logo_scale: f32,
    /// Centro horizontal del logotipo, en fracción del ancho.
    pub logo_x: f32,
    /// Centro vertical del logotipo, en fracción del alto.
    pub logo_y: f32,
    /// Desplazamiento vertical de la letra, en fracción del alto.
    pub lyric_offset: f32,
    /// Multiplicadores independientes del título, artista y línea de tiempo.
    pub title_scale: f32,
    pub artist_scale: f32,
    pub timeline_scale: f32,
    /// Escalas de álbum, sello y año en la fila de metadatos.
    pub meta_scales: [f32; 3],
    /// Multiplicador global del tamaño del grupo de metadatos.
    pub meta_group_scale: f32,
}

impl Default for EditorialStyle {
    fn default() -> Self {
        let preset = editorial_palette("referencia");
        Self {
            background: preset.background.into(),
            support: preset.support.into(),
            accent: preset.accent.into(),
            show_artist: true,
            photo_text_enabled: false,
            photo_text: None,
            photo_text_color: None,
            photo_text_offset_x: 0.0,
            photo_text_offset_y: 0.0,
            show_cover: true,
            cover_scale: 1.0,
            cover_x: 0.4375,
            cover_y: 0.2475,
            show_logo: true,
            logo_scale: 1.0,
            logo_x: 0.11,
            logo_y: 0.08,
            lyric_offset: 0.0,
            title_scale: 1.0,
            artist_scale: 1.0,
            timeline_scale: 1.0,
            meta_scales: [1.0; 3],
            meta_group_scale: 1.0,
        }
    }
}

/// Cómo entra la pantalla final.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndTransition {
    Fade,
    Cut,
}

/// Plataforma del cierre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndScreenKind {
    Youtube,
    Tiktok,
}

impl EndScreenKind {
    pub fn parse(value: &str) -> Self {
        if value == "tiktok" {
            Self::Tiktok
        } else {
            Self::Youtube
        }
    }
}

impl EndTransition {
    pub fn parse(value: &str) -> Self {
        if value == "cut" {
            Self::Cut
        } else {
            Self::Fade
        }
    }
}

/// Configuración de la pantalla final, compartida por todas las plantillas.
#[derive(Debug, Clone, PartialEq)]
pub struct EndScreenStyle {
    pub enabled: bool,
    pub kind: EndScreenKind,
    pub duration_ms: i64,
    pub audio_fade: bool,
    pub transition: EndTransition,
    pub message: String,
    pub cta: String,
    pub show_logo: bool,
    pub show_message: bool,
    pub show_cta: bool,
    pub show_zones: bool,
    pub show_subscribe_video: bool,
    pub background: String,
    pub text: String,
    pub accent: String,
    pub video_label: String,
    pub playlist_label: String,
}

impl Default for EndScreenStyle {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: EndScreenKind::Youtube,
            duration_ms: 6_000,
            audio_fade: true,
            transition: EndTransition::Fade,
            message: "Mira el video completo con letra en el canal".into(),
            cta: "Suscríbete para más".into(),
            show_logo: true,
            show_message: true,
            show_cta: true,
            show_zones: true,
            show_subscribe_video: true,
            background: "#101010".into(),
            text: "#F4EFE2".into(),
            accent: "#C6F24B".into(),
            video_label: "Video recomendado".into(),
            playlist_label: "Lista de reproducción".into(),
        }
    }
}

impl EditorialStyle {
    pub fn from_preset(id: &str, show_artist: bool, show_cover: bool, cover_scale: f32) -> Self {
        let preset = editorial_palette(id);
        Self {
            background: preset.background.into(),
            support: preset.support.into(),
            accent: preset.accent.into(),
            show_artist,
            photo_text_enabled: false,
            photo_text: None,
            photo_text_color: None,
            photo_text_offset_x: 0.0,
            photo_text_offset_y: 0.0,
            show_cover,
            cover_scale: cover_scale.clamp(0.6, 1.4),
            cover_x: 0.4375,
            cover_y: 0.2475,
            show_logo: true,
            logo_scale: 1.0,
            logo_x: 0.11,
            logo_y: 0.08,
            lyric_offset: 0.0,
            title_scale: 1.0,
            artist_scale: 1.0,
            timeline_scale: 1.0,
            meta_scales: [1.0; 3],
            meta_group_scale: 1.0,
        }
    }

    /// Colores válidos; si un valor manual no es un color, cae al preset.
    pub fn resolved(&self) -> ([u8; 3], [u8; 3], [u8; 3]) {
        let preset = editorial_palette("referencia");
        let parse = |value: &str, fallback: &str| {
            parse_hex_color(value)
                .or_else(|| parse_hex_color(fallback))
                .unwrap_or([0xE9, 0x71, 0x3D])
        };
        (
            parse(&self.background, preset.background),
            parse(&self.support, preset.support),
            parse(&self.accent, preset.accent),
        )
    }

    /// Color de texto sobre el bloque de fondo.
    pub fn ink_on_background(&self) -> String {
        let (background, support, _) = self.resolved();
        let bg = luminance(background);
        let sup = luminance(support);
        let dark = if sup < 0.45 { support } else { [16, 16, 16] };
        let light = if sup > 0.55 { support } else { [246, 246, 246] };
        rgb_hex(if bg > 0.45 { dark } else { light })
    }

    /// Color de texto sobre el panel de la fotografía.
    pub fn ink_on_support(&self) -> String {
        let (background, support, _) = self.resolved();
        let bg = luminance(background);
        let sup = luminance(support);
        let ink = if sup > 0.5 {
            if bg < 0.4 {
                background
            } else {
                [16, 16, 16]
            }
        } else if bg > 0.6 {
            background
        } else {
            [246, 246, 246]
        };
        rgb_hex(ink)
    }

    /// Texto claro para las superficies oscuras de la familia glossy.
    ///
    /// El fondo del reproductor se oscurece, así que el texto no puede salir de
    /// `ink_on_background`: usa el color más claro de la variación y, si los
    /// tres son oscuros, cae a un crema neutro.
    pub fn glossy_ink(&self) -> String {
        let (background, support, _) = self.resolved();
        let sup = luminance(support);
        let bg = luminance(background);
        if sup > 0.55 {
            rgb_hex(support)
        } else if bg > 0.55 {
            rgb_hex(background)
        } else {
            "#F4EFE2".into()
        }
    }

    pub fn accent_rgba(&self) -> [u8; 4] {
        let (_, _, accent) = self.resolved();
        [accent[0], accent[1], accent[2], 255]
    }

    /// Acento visible sobre las superficies oscuras del reproductor glossy.
    pub fn glossy_accent(&self) -> String {
        let accent = self.resolved().2;
        if luminance(accent) < 0.22 {
            rgb_hex(mix_rgb(accent, [255, 255, 255], 0.65))
        } else {
            rgb_hex(accent)
        }
    }

    pub fn accent_hex(&self) -> String {
        rgb_hex(self.resolved().2)
    }
}
