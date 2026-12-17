//! Aplicación de parámetros de la ventana al manifiesto y perfiles por formato.
//!
//! Params → manifiesto (apply_ui_params) es el único punto donde las
//! elecciones de la UI se vuelcan a la plantilla; preview y exportación
//! consumen el mismo manifiesto ya inyectado.

use kumbia_core::Template;

use crate::params::{
    default_fps, default_half, default_one, FormatProfiles, FormatSnapshot, Params,
};
use crate::resolve_template_id;

/// Vuelca las elecciones de la ventana en el manifiesto.
///
/// La ventana y la exportación deben resolver el mismo look. En vez de
/// mantener dos mapeos (`Params` → `Renderer` en preview y `Params` →
/// `Template` en export), se aplican aquí y **ambos pasan por
/// `manifest_look`**. Insertar los parámetros siempre —aunque el manifiesto no
/// los declare— evita que el MP4 salga con un estilo distinto al preview.
/// Encuadre que corresponde al formato activo.
///
/// Horizontal y vertical guardan su propio punto focal y zoom: acercar el
/// rostro en 9:16 no debe mover la foto del 16:9. `None` cae al valor legado,
/// que es el que traían los proyectos anteriores.
pub(crate) fn effective_framing(params: &Params) -> (f32, f32, f32) {
    let (x, y, zoom) = if params.format == "vertical" {
        (
            params.artwork_focus_x,
            params.artwork_focus_y,
            params.artwork_zoom,
        )
    } else {
        (
            params.artwork_h_focus_x.unwrap_or(params.artwork_focus_x),
            params.artwork_h_focus_y.unwrap_or(params.artwork_focus_y),
            params.artwork_h_zoom.unwrap_or(params.artwork_zoom),
        )
    };
    (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0), zoom.clamp(1.0, 3.0))
}

/// Acota los valores que un sidecar viejo o editado pudo dejar fuera de rango.
pub(crate) fn normalize_params(params: &mut Params) {
    params.artwork_focus_x = params.artwork_focus_x.clamp(0.0, 1.0);
    params.artwork_focus_y = params.artwork_focus_y.clamp(0.0, 1.0);
    params.artwork_zoom = params.artwork_zoom.clamp(1.0, 3.0);
    params.artwork_h_focus_x = params.artwork_h_focus_x.map(|v| v.clamp(0.0, 1.0));
    params.artwork_h_focus_y = params.artwork_h_focus_y.map(|v| v.clamp(0.0, 1.0));
    params.artwork_h_zoom = params.artwork_h_zoom.map(|v| v.clamp(1.0, 3.0));
}

pub(crate) fn apply_ui_params(template: &mut Template, params: &Params) {
    // Menús de la familia declarada (fuente única en `templates/familias/`):
    // antes esta función hardcodeaba supersets que podían divergir en
    // silencio del menú real (una paleta nueva caía al fallback del motor).
    // Los supersets quedan solo como respaldo si la familia no existe.
    let family = kumbia_render::templates::resolve_family(template);
    let spec = kumbia_render::family_by_id(&family);
    let owned = |values: &[&str]| {
        values
            .iter()
            .map(|value| (*value).to_string())
            .collect::<Vec<_>>()
    };
    let style_options = spec
        .as_ref()
        .map(|s| s.lyric_styles.clone())
        .unwrap_or_else(|| owned(&["gradient", "solid", "neon", "shadow"]));
    let palette_options = spec
        .as_ref()
        .map(|s| s.palettes.clone())
        .unwrap_or_else(|| {
            owned(&[
                "chicha", "fuego", "lima", "oceano", "violeta", "dorado", "cine",
            ])
        });
    let underline_options = spec
        .as_ref()
        .map(|s| s.underlines.clone())
        .unwrap_or_else(|| owned(&["brush", "thin", "none"]));
    let mut editorial_options: Vec<String> = kumbia_render::editorial_palettes()
        .iter()
        .map(|preset| preset.id.to_string())
        .collect();
    editorial_options.push("manual".to_string());

    let choices = [
        (
            "ficha",
            params.ficha.as_str(),
            "Ficha",
            &["full", "minimal", "hidden"][..],
        ),
        (
            "artwork_fit",
            params.artwork_fit.as_str(),
            "Ajuste de portada",
            &["cover", "contain"][..],
        ),
        (
            "highlight",
            params.highlight.as_str(),
            "Resaltado",
            &["wipe", "full"][..],
        ),
        (
            "backdrop_palette",
            params.backdrop_palette.as_str(),
            "Fondo",
            &[
                "auto", "violeta", "azul", "rojo", "naranja", "verde", "neutro", "manual",
            ][..],
        ),
        (
            "backdrop_direction",
            params.backdrop_direction.as_str(),
            "Dirección del fondo",
            &["diagonal", "vertical", "horizontal", "diagonal_inv"][..],
        ),
        (
            "lyric_weight",
            params.lyric_weight.as_str(),
            "Grosor de letra",
            &[
                "normal",
                "regular",
                "medium",
                "semibold",
                "bold",
                "extrabold",
                "black",
            ][..],
        ),
        (
            "lyric_align",
            params.lyric_align.as_str(),
            "Alineación de letra",
            &["left", "center", "right"][..],
        ),
    ];
    for (key, value, label, options) in choices {
        let mut options: Vec<String> = options.iter().map(|s| (*s).to_string()).collect();
        if !options.iter().any(|option| option == value) {
            options.push(value.to_string());
        }
        template.params.insert(
            key.to_string(),
            kumbia_core::ParamSpec {
                kind: kumbia_core::template::ParamKind::Choice { options },
                default: serde_json::json!(value),
                label: label.to_string(),
            },
        );
    }

    // Opciones gobernadas por la familia (arriba) y por el registro editorial.
    for (key, value, label, mut options) in [
        (
            "lyric_style",
            params.lyric_style.as_str(),
            "Estilo de letra",
            style_options,
        ),
        (
            "palette",
            params.palette.as_str(),
            "Paleta",
            palette_options,
        ),
        (
            "underline",
            params.underline.as_str(),
            "Subrayado",
            underline_options,
        ),
        (
            "editorial_palette",
            params.editorial_palette.as_str(),
            "Variación editorial",
            editorial_options,
        ),
    ] {
        // Un proyecto viejo pudo elegir un valor de otra familia (el catálogo
        // cambió por debajo). La plantilla efímera lo acepta para no fallar al
        // abrir; el motor ya cae a su valor de respaldo si no lo conoce.
        if !options.iter().any(|option| option == value) {
            options.push(value.to_string());
        }
        template.params.insert(
            key.to_string(),
            kumbia_core::ParamSpec {
                kind: kumbia_core::template::ParamKind::Choice { options },
                default: serde_json::json!(value),
                label: label.to_string(),
            },
        );
    }

    template.params.insert(
        "meta_overrides".into(),
        kumbia_core::ParamSpec {
            kind: kumbia_core::template::ParamKind::Choice {
                options: Vec::new(),
            },
            default: serde_json::json!(params.meta_overrides),
            label: "Ajustes de metadatos".into(),
        },
    );

    let (focus_x, focus_y, zoom) = effective_framing(params);
    // Un logo de fábrica usa la posición calibrada en el manifiesto. Los
    // `editorial_logo_*` viejos del sidecar solo mandan cuando el usuario los
    // tocó o eligió un logo propio.
    let keep_factory_logo = !params.logo_customized
        && params.editorial_logo_path.is_none()
        && (template.region("wordmark").is_some() || template.region("logo").is_some());
    for (key, value, min, max, label) in [
        ("artwork_focus_x", focus_x, 0.0, 1.0, "Encuadre horizontal"),
        ("artwork_focus_y", focus_y, 0.0, 1.0, "Encuadre vertical"),
        ("artwork_zoom", zoom, 1.0, 3.0, "Zoom de portada"),
        (
            "backdrop_intensity",
            params.backdrop_intensity.clamp(0.15, 1.0),
            0.15,
            1.0,
            "Intensidad del fondo",
        ),
        (
            "lyric_size",
            params.lyric_size.clamp(0.6, 1.6),
            0.6,
            1.6,
            "Tamaño de letra",
        ),
        (
            "lyric_line_height",
            params.lyric_line_height.clamp(0.8, 1.4),
            0.8,
            1.4,
            "Interlineado",
        ),
        (
            "lyric_lines",
            params.lyric_lines.clamp(1, 3) as f32,
            1.0,
            3.0,
            "Líneas visibles",
        ),
        (
            "lyric_gap",
            params.lyric_gap.clamp(0.5, 2.0),
            0.5,
            2.0,
            "Aire entre bloques",
        ),
        (
            "lyric_tracking",
            params.lyric_tracking.clamp(-6.0, 6.0),
            -6.0,
            6.0,
            "Espaciado de letra",
        ),
        (
            "editorial_cover_scale",
            params.editorial_cover_scale.clamp(0.6, 1.4),
            0.6,
            1.4,
            "Tamaño de la imagen",
        ),
        (
            "editorial_cover_x",
            params.editorial_cover_x.clamp(0.0, 1.0),
            0.0,
            1.0,
            "Posición horizontal de la imagen",
        ),
        (
            "editorial_cover_y",
            params.editorial_cover_y.clamp(0.0, 1.0),
            0.0,
            1.0,
            "Posición vertical de la imagen",
        ),
        (
            "editorial_logo_scale",
            params.editorial_logo_scale.clamp(0.5, 1.4),
            0.5,
            1.4,
            "Tamaño del logo",
        ),
        (
            "editorial_logo_x",
            params.editorial_logo_x.clamp(0.0, 1.0),
            0.0,
            1.0,
            "Posición horizontal del logo",
        ),
        (
            "editorial_logo_y",
            params.editorial_logo_y.clamp(0.0, 1.0),
            0.0,
            1.0,
            "Posición vertical del logo",
        ),
        (
            "editorial_lyric_offset",
            params.editorial_lyric_offset.clamp(-0.4, 0.4),
            -0.4,
            0.4,
            "Posición de la letra",
        ),
        (
            "editorial_title_scale",
            params.editorial_title_scale.clamp(0.6, 1.6),
            0.6,
            1.6,
            "Tamaño del título",
        ),
        (
            "editorial_artist_scale",
            params.editorial_artist_scale.clamp(0.6, 1.6),
            0.6,
            1.6,
            "Tamaño del artista",
        ),
        (
            "editorial_timeline_scale",
            params.editorial_timeline_scale.clamp(0.6, 1.6),
            0.6,
            1.6,
            "Tamaño de la línea de tiempo",
        ),
        (
            "editorial_meta_album",
            if params.format == "vertical" {
                params.editorial_meta_v_album
            } else {
                params.editorial_meta_h_album
            }
            .clamp(0.6, 1.6),
            0.6,
            1.6,
            "Tamaño del álbum",
        ),
        (
            "editorial_meta_label",
            if params.format == "vertical" {
                params.editorial_meta_v_label
            } else {
                params.editorial_meta_h_label
            }
            .clamp(0.6, 1.6),
            0.6,
            1.6,
            "Tamaño del sello",
        ),
        (
            "editorial_meta_year",
            if params.format == "vertical" {
                params.editorial_meta_v_year
            } else {
                params.editorial_meta_h_year
            }
            .clamp(0.6, 1.6),
            0.6,
            1.6,
            "Tamaño del año",
        ),
        (
            "meta_group_x",
            params.meta_group_x.clamp(-0.5, 0.5),
            -0.5,
            0.5,
            "Posición horizontal del grupo",
        ),
        (
            "meta_group_y",
            params.meta_group_y.clamp(-0.5, 0.5),
            -0.5,
            0.5,
            "Posición vertical del grupo",
        ),
        (
            "meta_group_scale",
            params.meta_group_scale.clamp(0.8, 2.0),
            0.8,
            2.0,
            "Tamaño del grupo",
        ),
        (
            "photo_text_offset_x",
            params.photo_text_offset_x.clamp(-1.0, 1.0),
            -1.0,
            1.0,
            "Posición horizontal del texto sobre la foto",
        ),
        (
            "photo_text_offset_y",
            params.photo_text_offset_y.clamp(-1.0, 1.0),
            -1.0,
            1.0,
            "Posición vertical del texto sobre la foto",
        ),
    ] {
        if keep_factory_logo
            && matches!(
                key,
                "editorial_logo_scale" | "editorial_logo_x" | "editorial_logo_y"
            )
        {
            continue;
        }
        template.params.insert(
            key.to_string(),
            kumbia_core::ParamSpec {
                kind: kumbia_core::template::ParamKind::Number { min, max },
                default: serde_json::json!(value),
                label: label.to_string(),
            },
        );
    }

    // Los colores no son una lista cerrada: se validan al renderizar. El tipo
    // `choice` sin opciones solo documenta que la ventana los elige.
    for (key, value, label) in [
        (
            "backdrop_color",
            params.backdrop_color.as_str(),
            "Color del fondo",
        ),
        (
            "backdrop_glow",
            params.backdrop_glow.as_str(),
            "Color del resplandor",
        ),
        (
            "lyric_color",
            params.lyric_color.as_str(),
            "Color de la letra",
        ),
        (
            "editorial_bg",
            params.editorial_bg.as_str(),
            "Fondo editorial",
        ),
        (
            "editorial_support",
            params.editorial_support.as_str(),
            "Apoyo editorial",
        ),
        (
            "editorial_accent",
            params.editorial_accent.as_str(),
            "Acento editorial",
        ),
    ] {
        template.params.insert(
            key.to_string(),
            kumbia_core::ParamSpec {
                kind: kumbia_core::template::ParamKind::Choice {
                    options: Vec::new(),
                },
                default: serde_json::json!(value),
                label: label.to_string(),
            },
        );
    }

    // Pantalla final: parámetros globales que la ventana inyecta en cualquier
    // plantilla. Los textos y colores libres usan `choice` sin opciones.
    template.params.insert(
        "end_screen_duration".into(),
        kumbia_core::ParamSpec {
            kind: kumbia_core::template::ParamKind::Number {
                min: 2.0,
                max: 20.0,
            },
            default: serde_json::json!(params.end_screen_duration.clamp(2.0, 20.0)),
            label: "Duración del cierre".into(),
        },
    );
    template.params.insert(
        "tiktok_end_screen_duration".into(),
        kumbia_core::ParamSpec {
            kind: kumbia_core::template::ParamKind::Number {
                min: 2.0,
                max: 20.0,
            },
            default: serde_json::json!(params.tiktok_end_screen_duration.clamp(2.0, 20.0)),
            label: "Duración del cierre de TikTok".into(),
        },
    );
    for (key, value, label) in [
        (
            "end_screen_enabled",
            params.end_screen_enabled,
            "Incluir pantalla final",
        ),
        (
            "tiktok_end_screen_enabled",
            params.tiktok_end_screen_enabled,
            "Incluir cierre de TikTok",
        ),
        (
            "end_screen_show_subscribe_video",
            params.end_screen_show_subscribe_video,
            "Mostrar animación de suscripción",
        ),
        (
            "end_screen_show_logo",
            params.end_screen_show_logo,
            "Mostrar logo",
        ),
        (
            "end_screen_show_message",
            params.end_screen_show_message,
            "Mostrar mensaje",
        ),
        (
            "end_screen_show_cta",
            params.end_screen_show_cta,
            "Mostrar llamada",
        ),
        (
            "end_screen_show_zones",
            params.end_screen_show_zones,
            "Mostrar zonas de YouTube",
        ),
        (
            "end_screen_audio_fade",
            params.end_screen_audio_fade,
            "Fundir audio",
        ),
    ] {
        template.params.insert(
            key.to_string(),
            kumbia_core::ParamSpec {
                kind: kumbia_core::template::ParamKind::Bool,
                default: serde_json::json!(value),
                label: label.to_string(),
            },
        );
    }
    for (key, value, label) in [
        (
            "end_screen_message",
            params.end_screen_message.as_str(),
            "Mensaje del cierre",
        ),
        (
            "end_screen_cta",
            params.end_screen_cta.as_str(),
            "Llamada a la acción",
        ),
        (
            "end_screen_transition",
            params.end_screen_transition.as_str(),
            "Transición del cierre",
        ),
        (
            "end_screen_bg",
            params.end_screen_bg.as_str(),
            "Fondo del cierre",
        ),
        (
            "end_screen_text",
            params.end_screen_text.as_str(),
            "Texto del cierre",
        ),
        (
            "end_screen_accent",
            params.end_screen_accent.as_str(),
            "Acento del cierre",
        ),
        (
            "end_screen_video_label",
            params.end_screen_video_label.as_str(),
            "Zona de video",
        ),
        (
            "end_screen_playlist_label",
            params.end_screen_playlist_label.as_str(),
            "Zona de lista",
        ),
    ] {
        template.params.insert(
            key.to_string(),
            kumbia_core::ParamSpec {
                kind: kumbia_core::template::ParamKind::Choice {
                    options: Vec::new(),
                },
                default: serde_json::json!(value),
                label: label.to_string(),
            },
        );
    }

    // La tipografía es un catálogo dinámico (empaquetadas + sistema), no una
    // lista fija del manifiesto; el tipo `choice` sin opciones solo documenta
    // que se elige de una lista.
    template.params.insert(
        "font".into(),
        kumbia_core::ParamSpec {
            kind: kumbia_core::template::ParamKind::Choice {
                options: Vec::new(),
            },
            default: serde_json::json!(params.font),
            label: "Tipografía".into(),
        },
    );

    for (key, value, label) in [
        (
            "editorial_show_artist",
            params.editorial_show_artist,
            "Mostrar artista",
        ),
        (
            "photo_text_enabled",
            params.photo_text_enabled,
            "Mostrar texto sobre la foto",
        ),
        (
            "editorial_show_cover",
            params.editorial_show_cover,
            "Mostrar imagen",
        ),
        (
            "editorial_show_logo",
            params.editorial_show_logo,
            "Mostrar logotipo",
        ),
    ] {
        template.params.insert(
            key.to_string(),
            kumbia_core::ParamSpec {
                kind: kumbia_core::template::ParamKind::Bool,
                default: serde_json::json!(value),
                label: label.to_string(),
            },
        );
    }

    // Texto libre de la foto editorial. Se modela como elección sin opciones,
    // igual que la tipografía: el valor lo pone la ventana.
    template.params.insert(
        "editorial_photo_text".into(),
        kumbia_core::ParamSpec {
            kind: kumbia_core::template::ParamKind::Choice {
                options: Vec::new(),
            },
            default: serde_json::json!(params.editorial_photo_text),
            label: "Texto sobre la foto".into(),
        },
    );
}

/// Parámetros de fábrica para una plantilla y un formato.
///
/// Conserva el diseño elegido y vuelve cada ajuste al valor declarado por su
/// manifiesto; los que el manifiesto no declara caen a [`Params::default`].
/// La portada elegida a mano, el encuadre y el fps también vuelven al inicio.
pub(crate) fn default_params_for(template: &Template, format: &str) -> Params {
    let mut params = Params {
        format: format.to_string(),
        template: Some(template.id.clone()),
        ..Params::default()
    };

    let text = |key: &str| {
        template
            .param_default(key)
            .and_then(|value| value.as_str())
            .map(str::to_string)
    };
    if let Some(value) = text("ficha") {
        params.ficha = value;
    }
    if let Some(value) = text("font") {
        params.font = value;
    }
    if let Some(value) = text("lyric_style") {
        params.lyric_style = value;
    }
    if let Some(value) = text("palette") {
        params.palette = value;
    }
    if let Some(value) = text("underline") {
        params.underline = value;
    }
    if let Some(value) = text("highlight") {
        params.highlight = value;
    }
    if let Some(value) = text("backdrop_palette") {
        params.backdrop_palette = value;
    }
    if let Some(value) = text("backdrop_color") {
        params.backdrop_color = value;
    }
    if let Some(value) = text("backdrop_glow") {
        params.backdrop_glow = value;
    }
    if let Some(value) = text("backdrop_direction") {
        params.backdrop_direction = value;
    }
    if let Some(value) = text("editorial_palette") {
        params.editorial_palette = value;
    }
    if let Some(value) = text("editorial_bg") {
        params.editorial_bg = value;
    }
    if let Some(value) = text("editorial_support") {
        params.editorial_support = value;
    }
    if let Some(value) = text("editorial_accent") {
        params.editorial_accent = value;
    }
    if let Some(value) = template
        .param_default("editorial_show_artist")
        .and_then(serde_json::Value::as_bool)
    {
        params.editorial_show_artist = value;
    }
    if let Some(value) = template
        .param_default("editorial_show_cover")
        .and_then(serde_json::Value::as_bool)
    {
        params.editorial_show_cover = value;
    }
    if let Some(value) = template
        .param_default("editorial_show_logo")
        .and_then(serde_json::Value::as_bool)
    {
        params.editorial_show_logo = value;
    }
    if let Some(value) = text("lyric_weight") {
        params.lyric_weight = value;
    }
    if let Some(value) = text("lyric_color") {
        params.lyric_color = value;
    }
    if let Some(value) = text("lyric_align") {
        params.lyric_align = value;
    }
    if let Some(value) = text("artwork_fit") {
        params.artwork_fit = value;
    }

    let number = |key: &str| {
        template
            .param_default(key)
            .and_then(serde_json::Value::as_f64)
    };
    if let Some(value) = number("backdrop_intensity") {
        params.backdrop_intensity = value as f32;
    }
    if let Some(value) = number("lyric_size") {
        params.lyric_size = value as f32;
    }
    if let Some(value) = number("editorial_cover_scale") {
        params.editorial_cover_scale = value as f32;
    }
    if let Some(value) = number("editorial_cover_x") {
        params.editorial_cover_x = value as f32;
    }
    if let Some(value) = number("editorial_cover_y") {
        params.editorial_cover_y = value as f32;
    }
    if let Some(value) = number("editorial_logo_scale") {
        params.editorial_logo_scale = value as f32;
    }
    if let Some(value) = number("editorial_logo_x") {
        params.editorial_logo_x = value as f32;
    }
    if let Some(value) = number("editorial_logo_y") {
        params.editorial_logo_y = value as f32;
    }
    if let Some(value) = number("editorial_lyric_offset") {
        params.editorial_lyric_offset = value as f32;
    }
    if let Some(value) = number("lyric_line_height") {
        params.lyric_line_height = value as f32;
    }
    if let Some(value) = number("lyric_gap") {
        params.lyric_gap = value as f32;
    }
    if let Some(value) = number("lyric_tracking") {
        params.lyric_tracking = value as f32;
    }
    if let Some(value) = template
        .param_default("lyric_lines")
        .and_then(serde_json::Value::as_u64)
    {
        params.lyric_lines = value.clamp(1, 3) as u32;
    }

    // Portada, encuadre y fps: los valores de la primera apertura.
    params.artwork_path = None;
    params.badge_path = None;
    params.artwork_focus_x = default_half();
    params.artwork_focus_y = default_half();
    params.artwork_zoom = default_one();
    params.artwork_h_focus_x = None;
    params.artwork_h_focus_y = None;
    params.artwork_h_zoom = None;
    params
}

fn template_default_f32(template: &Template, key: &str, fallback: f32) -> f32 {
    template
        .param_default(key)
        .and_then(serde_json::Value::as_f64)
        .map(|value| value as f32)
        .unwrap_or(fallback)
}

/// Los tres controles retirados de Letra vuelven al valor del manifiesto.
pub(crate) fn reset_removed_lyric_params(params: &mut Params, template: &Template) {
    params.lyric_line_height = template_default_f32(template, "lyric_line_height", 1.0);
    params.lyric_gap = template_default_f32(template, "lyric_gap", 1.0);
    params.lyric_tracking = template_default_f32(template, "lyric_tracking", -1.0);
}

/// Copia lo que pertenece a la canción y a la identidad, no a la composición.
///
/// El interlineado, el aire y el espaciado de letra no se comparten: cada
/// formato los resuelve desde el manifiesto de su propia plantilla.
fn share_params(target: &mut Params, source: &Params) {
    target.artwork_path = source.artwork_path.clone();
    target.artwork_none = source.artwork_none;
    target.artwork_fit = source.artwork_fit.clone();
    target.badge_path = source.badge_path.clone();
    target.editorial_logo_path = source.editorial_logo_path.clone();
    target.font = source.font.clone();
    target.editorial_photo_text = source.editorial_photo_text.clone();
    target.photo_text_enabled = source.photo_text_enabled;
    target.lyric_weight = source.lyric_weight.clone();
    target.lyric_size = source.lyric_size;
    target.lyric_color = source.lyric_color.clone();
    target.lyric_align = source.lyric_align.clone();
    target.lyric_lines = source.lyric_lines;
    target.meta_overrides = source.meta_overrides.clone();
    target.family_profiles = source.family_profiles.clone();
}

fn counterpart_format(format: &str) -> &'static str {
    if format == "vertical" {
        "landscape"
    } else {
        "vertical"
    }
}

fn counterpart_template_id(params: &Params) -> String {
    let id = resolve_template_id(params);
    kumbia_render::template_catalog()
        .iter()
        .find(|template| template.id == id)
        .map(|template| template.counterpart.clone())
        .unwrap_or_else(|| {
            if params.format == "vertical" {
                "T1_POLAROID".to_string()
            } else {
                "T3".to_string()
            }
        })
}

/// Garantiza una instantánea por formato y mantiene sincronizados los datos
/// compartidos. La instantánea del formato activo sale de `params`.
pub(crate) fn ensure_format_profiles(
    params: &Params,
    fps: u32,
    mut profiles: FormatProfiles,
) -> FormatProfiles {
    let current = params.format.clone();
    let other = counterpart_format(&current).to_string();

    for (format, snapshot) in profiles.iter_mut() {
        snapshot.params.format = format.clone();
        snapshot.fps = crate::params::normalize_fps(snapshot.fps);
        normalize_params(&mut snapshot.params);
        if let Ok(template) =
            kumbia_render::embedded_template(resolve_template_id(&snapshot.params))
        {
            reset_removed_lyric_params(&mut snapshot.params, &template);
        }
        share_params(&mut snapshot.params, params);
    }

    let mut current_params = params.clone();
    normalize_params(&mut current_params);
    if let Ok(template) = kumbia_render::embedded_template(resolve_template_id(params)) {
        reset_removed_lyric_params(&mut current_params, &template);
    }
    profiles.insert(
        current,
        FormatSnapshot {
            params: current_params,
            fps,
        },
    );

    if let std::collections::btree_map::Entry::Vacant(entry) = profiles.entry(other) {
        let counterpart = counterpart_template_id(params);
        if let Ok(template) = kumbia_render::embedded_template(&counterpart) {
            let mut other_params = default_params_for(&template, entry.key());
            reset_removed_lyric_params(&mut other_params, &template);
            share_params(&mut other_params, params);
            normalize_params(&mut other_params);
            entry.insert(FormatSnapshot {
                params: other_params,
                fps: default_fps(),
            });
        }
    }

    profiles
}
