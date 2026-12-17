//! Parámetros del proyecto y defaults del sidecar.

use std::collections::BTreeMap;

use kumbia_render::MetaOverrides;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct TypeProfile {
    pub(crate) font: String,
    pub(crate) weight: String,
    pub(crate) size: f32,
    pub(crate) color: String,
    pub(crate) align: String,
    pub(crate) lines: u32,
    #[serde(default)]
    pub(crate) lyric_style: Option<String>,
    #[serde(default)]
    pub(crate) palette: Option<String>,
    #[serde(default)]
    pub(crate) underline: Option<String>,
    #[serde(default)]
    pub(crate) backdrop_palette: Option<String>,
    #[serde(default)]
    pub(crate) backdrop_color: Option<String>,
    #[serde(default)]
    pub(crate) backdrop_glow: Option<String>,
    #[serde(default)]
    pub(crate) backdrop_intensity: Option<f32>,
    #[serde(default)]
    pub(crate) backdrop_direction: Option<String>,
}

/// Perfiles por familia como mapa abierto: una cuarta familia persiste sin
/// tocar el modelo. Clave ausente = esa familia todavía no tiene preferencias.
pub(crate) type FamilyTypeProfiles = BTreeMap<String, TypeProfile>;

/// Parámetros que el usuario puede cambiar sin romper la identidad.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Params {
    /// `full`, `minimal` o `hidden`.
    pub(crate) ficha: String,
    /// `landscape` (16:9) o `vertical` (9:16).
    #[serde(default = "default_format")]
    pub(crate) format: String,
    /// Identificador de la plantilla (`T1`, `T2`, `T5_SPLIT`, `T3`, ...).
    #[serde(default)]
    pub(crate) template: Option<String>,
    /// Identificador de la fuente para la letra (`lilita_one`, `sora`, `montserrat`, `system:Arial`, ...).
    #[serde(default = "default_font")]
    pub(crate) font: String,
    /// `gradient`, `solid`, `neon` o `shadow`.
    #[serde(default = "default_style")]
    pub(crate) lyric_style: String,
    /// Paleta del degradado: `chicha`, `fuego`, `lima`, `oceano`, `violeta`, `dorado`, `cine`.
    #[serde(default = "default_palette")]
    pub(crate) palette: String,
    /// Subrayado de la línea activa: `brush`, `thin` o `none`.
    #[serde(default = "default_underline")]
    pub(crate) underline: String,
    /// Resaltado de la línea activa: `wipe` (barrido) o `full` (completo).
    #[serde(default = "default_highlight")]
    pub(crate) highlight: String,
    /// Ruta de una imagen elegida a mano; si falta, se usa la portada del audio.
    #[serde(default)]
    pub(crate) artwork_path: Option<String>,
    /// Oculta la portada: ni la elegida ni la del audio.
    #[serde(default)]
    pub(crate) artwork_none: bool,
    /// Punto focal horizontal de la portada (0–1).
    #[serde(default = "default_half")]
    pub(crate) artwork_focus_x: f32,
    /// Punto focal vertical de la portada (0–1).
    #[serde(default = "default_half")]
    pub(crate) artwork_focus_y: f32,
    /// Zoom de la portada; 1.0 cubre la región.
    #[serde(default = "default_one")]
    pub(crate) artwork_zoom: f32,
    /// Encuadre de la portada: `cover` (llenar) o `contain` (ver completa).
    #[serde(default = "default_cover")]
    pub(crate) artwork_fit: String,
    /// Paleta del fondo degradado: `auto`, un preset o `manual`.
    #[serde(default = "default_auto")]
    pub(crate) backdrop_palette: String,
    /// Color primario manual del degradado (`auto` usa preset/foto).
    #[serde(default = "default_auto")]
    pub(crate) backdrop_color: String,
    /// Color del resplandor manual (`auto` usa preset/foto).
    #[serde(default = "default_auto")]
    pub(crate) backdrop_glow: String,
    /// Presencia del degradado, de 0.15 a 1.0.
    #[serde(default = "default_backdrop_intensity")]
    pub(crate) backdrop_intensity: f32,
    /// `diagonal`, `vertical`, `horizontal` o `diagonal_inv`.
    #[serde(default = "default_diagonal")]
    pub(crate) backdrop_direction: String,
    /// Imagen del disco/insignia de la familia Editorial.
    #[serde(default)]
    pub(crate) badge_path: Option<String>,
    /// Logo propio para la esquina superior de Editorial; `null` usa el oficial.
    #[serde(default)]
    pub(crate) editorial_logo_path: Option<String>,
    #[serde(default = "default_true")]
    pub(crate) editorial_show_logo: bool,
    #[serde(default = "default_one")]
    pub(crate) editorial_logo_scale: f32,
    /// Centro horizontal del logo editorial, en fracción del ancho.
    #[serde(default = "default_logo_x")]
    pub(crate) editorial_logo_x: f32,
    /// Centro vertical del logo editorial, en fracción del alto.
    #[serde(default = "default_logo_y")]
    pub(crate) editorial_logo_y: f32,
    /// El usuario ajustó tamaño o posición del logo. `false` = de fábrica.
    #[serde(default)]
    pub(crate) logo_customized: bool,
    /// Desplazamiento vertical de la letra editorial, en fracción del alto.
    #[serde(default = "default_lyric_offset")]
    pub(crate) editorial_lyric_offset: f32,
    /// Variación editorial: una de las nueve, o `manual`.
    #[serde(default = "default_editorial_palette")]
    pub(crate) editorial_palette: String,
    /// Colores manuales de la familia Editorial.
    #[serde(default = "default_auto")]
    pub(crate) editorial_bg: String,
    #[serde(default = "default_auto")]
    pub(crate) editorial_support: String,
    #[serde(default = "default_auto")]
    pub(crate) editorial_accent: String,
    #[serde(default = "default_true")]
    pub(crate) editorial_show_artist: bool,
    /// Texto propio sobre la foto; vacío usa el nombre del artista.
    #[serde(default)]
    pub(crate) editorial_photo_text: String,
    /// Muestra el texto sobre la foto en plantillas que no son Editorial.
    #[serde(default)]
    pub(crate) photo_text_enabled: bool,
    /// Desplazamiento horizontal del texto sobre la foto, en fracción del ancho.
    #[serde(default)]
    pub(crate) photo_text_offset_x: f32,
    /// Desplazamiento vertical del texto sobre la foto, en fracción del alto.
    #[serde(default)]
    pub(crate) photo_text_offset_y: f32,
    #[serde(default = "default_true")]
    pub(crate) editorial_show_cover: bool,
    #[serde(default = "default_one")]
    pub(crate) editorial_cover_scale: f32,
    /// Centro horizontal de la imagen editorial, en fracción del ancho.
    #[serde(default = "default_cover_x")]
    pub(crate) editorial_cover_x: f32,
    /// Centro vertical de la imagen editorial, en fracción del alto.
    #[serde(default = "default_cover_y")]
    pub(crate) editorial_cover_y: f32,
    /// Multiplicador del título junto a la barra editorial.
    #[serde(default = "default_one")]
    pub(crate) editorial_title_scale: f32,
    /// Multiplicador del artista junto a la barra editorial.
    #[serde(default = "default_one")]
    pub(crate) editorial_artist_scale: f32,
    /// Multiplicador de la línea de tiempo editorial.
    #[serde(default = "default_one")]
    pub(crate) editorial_timeline_scale: f32,
    /// Tamaños de los tres metadatos, independientes por formato.
    #[serde(default = "default_one")]
    pub(crate) editorial_meta_h_album: f32,
    #[serde(default = "default_one")]
    pub(crate) editorial_meta_h_label: f32,
    #[serde(default = "default_one")]
    pub(crate) editorial_meta_h_year: f32,
    #[serde(default = "default_one")]
    pub(crate) editorial_meta_v_album: f32,
    #[serde(default = "default_one")]
    pub(crate) editorial_meta_v_label: f32,
    #[serde(default = "default_one")]
    pub(crate) editorial_meta_v_year: f32,
    /// Desplazamiento del grupo de pista, en fracción del lienzo.
    #[serde(default)]
    pub(crate) meta_group_x: f32,
    #[serde(default)]
    pub(crate) meta_group_y: f32,
    /// Multiplicador global del tamaño de los metadatos.
    #[serde(default = "default_one")]
    pub(crate) meta_group_scale: f32,
    /// Ajustes de posición y color por campo de metadato.
    #[serde(default)]
    pub(crate) meta_overrides: MetaOverrides,
    /// Pantalla final compartida por todas las plantillas.
    #[serde(default)]
    pub(crate) end_screen_enabled: bool,
    #[serde(default = "default_end_duration")]
    pub(crate) end_screen_duration: f32,
    /// Cierre exclusivo de TikTok, solo vertical.
    #[serde(default)]
    pub(crate) tiktok_end_screen_enabled: bool,
    #[serde(default = "default_end_duration")]
    pub(crate) tiktok_end_screen_duration: f32,
    /// Animación de suscripción dentro del cierre de YouTube.
    #[serde(default = "default_true")]
    pub(crate) end_screen_show_subscribe_video: bool,
    #[serde(default = "default_end_message")]
    pub(crate) end_screen_message: String,
    #[serde(default = "default_end_cta")]
    pub(crate) end_screen_cta: String,
    #[serde(default = "default_true")]
    pub(crate) end_screen_show_logo: bool,
    #[serde(default = "default_true")]
    pub(crate) end_screen_show_message: bool,
    #[serde(default = "default_true")]
    pub(crate) end_screen_show_cta: bool,
    #[serde(default = "default_true")]
    pub(crate) end_screen_show_zones: bool,
    #[serde(default = "default_true")]
    pub(crate) end_screen_audio_fade: bool,
    #[serde(default = "default_end_transition")]
    pub(crate) end_screen_transition: String,
    #[serde(default = "default_end_bg")]
    pub(crate) end_screen_bg: String,
    #[serde(default = "default_end_text")]
    pub(crate) end_screen_text: String,
    #[serde(default = "default_end_accent")]
    pub(crate) end_screen_accent: String,
    #[serde(default = "default_end_video_label")]
    pub(crate) end_screen_video_label: String,
    #[serde(default = "default_end_playlist_label")]
    pub(crate) end_screen_playlist_label: String,
    /// Multiplicador del tamaño de letra (0.6–1.6).
    #[serde(default = "default_one")]
    pub(crate) lyric_size: f32,
    /// `normal`, `semibold` o `bold`.
    #[serde(default = "default_lyric_weight")]
    pub(crate) lyric_weight: String,
    /// Color manual de la letra (`auto` usa la paleta del estilo).
    #[serde(default = "default_auto")]
    pub(crate) lyric_color: String,
    /// `left`, `center` o `right`.
    #[serde(default = "default_lyric_align")]
    pub(crate) lyric_align: String,
    /// Multiplicador del interlineado (0.8–1.4).
    #[serde(default = "default_one")]
    pub(crate) lyric_line_height: f32,
    /// Bloques visibles a la vez: 1, 2 o 3.
    #[serde(default = "default_lyric_lines")]
    pub(crate) lyric_lines: u32,
    /// Multiplicador del aire entre bloques (0.5–2.0).
    #[serde(default = "default_one")]
    pub(crate) lyric_gap: f32,
    /// Espaciado entre caracteres, en píxeles (-6–6).
    #[serde(default = "default_neg_one")]
    pub(crate) lyric_tracking: f32,
    /// Encuadre horizontal independiente del vertical.
    #[serde(default)]
    pub(crate) artwork_h_focus_x: Option<f32>,
    #[serde(default)]
    pub(crate) artwork_h_focus_y: Option<f32>,
    #[serde(default)]
    pub(crate) artwork_h_zoom: Option<f32>,
    /// Preferencias por familia —tipografía, aspecto y fondo—, persistidas
    /// con el proyecto como mapa abierto.
    #[serde(default)]
    pub(crate) family_profiles: FamilyTypeProfiles,
    /// Marcas del fragmento; `None` deja que la ventana use 0 / duración.
    #[serde(default)]
    pub(crate) clip_from: Option<f32>,
    #[serde(default)]
    pub(crate) clip_to: Option<f32>,
}

/// Ajustes de composición y salida de un formato.
///
/// Horizontal y vertical guardan su propia copia: cambiar de formato no arrastra
/// tamaños, posición de letra, colores, cierre ni recorte. La canción, la letra,
/// los metadatos, la tipografía y los archivos de imagen/logo son compartidos.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct FormatSnapshot {
    #[serde(default)]
    pub(crate) params: Params,
    #[serde(default = "default_fps")]
    pub(crate) fps: u32,
}

pub(crate) type FormatProfiles = BTreeMap<String, FormatSnapshot>;

pub(crate) fn default_fps() -> u32 {
    60
}

/// Fps que la ventana sabe mostrar: 30 o 60. Un valor ajeno (sidecar editado
/// a mano) vuelve al de fábrica en vez de dejar el selector en blanco.
pub(crate) fn normalize_fps(fps: u32) -> u32 {
    if fps == 30 || fps == 60 {
        fps
    } else {
        default_fps()
    }
}

pub(crate) fn default_format() -> String {
    "landscape".into()
}

pub(crate) fn default_style() -> String {
    "gradient".into()
}

pub(crate) fn default_palette() -> String {
    "chicha".into()
}

pub(crate) fn default_underline() -> String {
    "brush".into()
}

pub(crate) fn default_highlight() -> String {
    "wipe".into()
}

pub(crate) fn default_half() -> f32 {
    0.5
}

pub(crate) fn default_one() -> f32 {
    1.0
}

pub(crate) fn default_cover() -> String {
    "cover".into()
}

pub(crate) fn default_lyric_offset() -> f32 {
    0.0
}

pub(crate) fn default_logo_x() -> f32 {
    0.11
}

pub(crate) fn default_logo_y() -> f32 {
    0.08
}

pub(crate) fn default_cover_x() -> f32 {
    0.4375
}

pub(crate) fn default_cover_y() -> f32 {
    0.2475
}

pub(crate) fn default_neg_one() -> f32 {
    -1.0
}

pub(crate) fn default_auto() -> String {
    "auto".into()
}

pub(crate) fn default_backdrop_intensity() -> f32 {
    0.6
}

pub(crate) fn default_diagonal() -> String {
    "diagonal".into()
}

pub(crate) fn default_lyric_weight() -> String {
    "normal".into()
}

pub(crate) fn default_lyric_align() -> String {
    "center".into()
}

pub(crate) fn default_lyric_lines() -> u32 {
    3
}

pub(crate) fn default_true() -> bool {
    true
}

pub(crate) fn default_editorial_palette() -> String {
    "referencia".into()
}

pub(crate) fn default_font() -> String {
    "lilita_one".into()
}

pub(crate) fn default_end_duration() -> f32 {
    6.0
}

pub(crate) fn default_end_message() -> String {
    "Mira el video completo con letra en el canal".into()
}

pub(crate) fn default_end_cta() -> String {
    "Suscríbete para más".into()
}

pub(crate) fn default_end_transition() -> String {
    "fade".into()
}

pub(crate) fn default_end_bg() -> String {
    "#101010".into()
}

pub(crate) fn default_end_text() -> String {
    "#F4EFE2".into()
}

pub(crate) fn default_end_accent() -> String {
    "#C6F24B".into()
}

pub(crate) fn default_end_video_label() -> String {
    "Video recomendado".into()
}

pub(crate) fn default_end_playlist_label() -> String {
    "Lista de reproducción".into()
}

impl Default for Params {
    fn default() -> Self {
        Self {
            ficha: "full".into(),
            format: default_format(),
            lyric_style: default_style(),
            palette: default_palette(),
            underline: default_underline(),
            highlight: default_highlight(),
            artwork_path: None,
            artwork_none: false,
            artwork_focus_x: default_half(),
            artwork_focus_y: default_half(),
            artwork_zoom: default_one(),
            artwork_fit: default_cover(),
            backdrop_palette: default_auto(),
            backdrop_color: default_auto(),
            backdrop_glow: default_auto(),
            backdrop_intensity: default_backdrop_intensity(),
            backdrop_direction: default_diagonal(),
            badge_path: None,
            editorial_logo_path: None,
            editorial_show_logo: true,
            editorial_logo_scale: default_one(),
            editorial_logo_x: default_logo_x(),
            editorial_logo_y: default_logo_y(),
            logo_customized: false,
            editorial_lyric_offset: default_lyric_offset(),
            editorial_palette: default_editorial_palette(),
            editorial_bg: default_auto(),
            editorial_support: default_auto(),
            editorial_accent: default_auto(),
            editorial_show_artist: true,
            editorial_photo_text: String::new(),
            photo_text_enabled: false,
            photo_text_offset_x: 0.0,
            photo_text_offset_y: 0.0,
            editorial_show_cover: true,
            editorial_cover_scale: default_one(),
            editorial_cover_x: default_cover_x(),
            editorial_cover_y: default_cover_y(),
            editorial_title_scale: default_one(),
            editorial_artist_scale: default_one(),
            editorial_timeline_scale: default_one(),
            editorial_meta_h_album: default_one(),
            editorial_meta_h_label: default_one(),
            editorial_meta_h_year: default_one(),
            editorial_meta_v_album: default_one(),
            editorial_meta_v_label: default_one(),
            editorial_meta_v_year: default_one(),
            meta_group_x: 0.0,
            meta_group_y: 0.0,
            meta_group_scale: 1.0,
            meta_overrides: MetaOverrides::new(),
            end_screen_enabled: false,
            end_screen_duration: default_end_duration(),
            tiktok_end_screen_enabled: false,
            tiktok_end_screen_duration: default_end_duration(),
            end_screen_show_subscribe_video: true,
            end_screen_message: default_end_message(),
            end_screen_cta: default_end_cta(),
            end_screen_show_logo: true,
            end_screen_show_message: true,
            end_screen_show_cta: true,
            end_screen_show_zones: true,
            end_screen_audio_fade: true,
            end_screen_transition: default_end_transition(),
            end_screen_bg: default_end_bg(),
            end_screen_text: default_end_text(),
            end_screen_accent: default_end_accent(),
            end_screen_video_label: default_end_video_label(),
            end_screen_playlist_label: default_end_playlist_label(),
            lyric_size: default_one(),
            lyric_weight: default_lyric_weight(),
            lyric_color: default_auto(),
            lyric_align: default_lyric_align(),
            lyric_line_height: default_one(),
            lyric_lines: default_lyric_lines(),
            lyric_gap: default_one(),
            lyric_tracking: default_neg_one(),
            artwork_h_focus_x: None,
            artwork_h_focus_y: None,
            artwork_h_zoom: None,
            family_profiles: FamilyTypeProfiles::default(),
            clip_from: None,
            clip_to: None,
            template: Some("T1_POLAROID".into()),
            font: default_font(),
        }
    }
}
