//! Tubería de exportación: fotogramas → FFmpeg → MP4.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use kumbia_core::{LyricDoc, Meta, RenderSpec, RockolaProject, Template};

/// Preset de x264 para las exportaciones. `medium` conserva más detalle que
/// `veryfast` (logos, tipografía y degradados) sin disparar el tiempo de render.
const X264_PRESET: &str = "medium";

use crate::renderer::{
    editorial_palette, ArtworkFit, EditorialStyle, EndScreenKind, EndScreenStyle, EndTransition,
    FichaLevel, GradientDirection, GradientStyle, HighlightMode, Look, LyricLayout, LyricWeight,
    MetaOverrides, Renderer, RockolaCueView, RockolaSegmentView,
};
use crate::{RenderError, Skin};

/// Todo lo necesario para producir un archivo de video.
pub struct RenderJob<'a> {
    pub audio: &'a Path,
    pub lyrics: &'a LyricDoc,
    pub template: &'a Template,
    pub spec: RenderSpec,
    /// Duración total del audio. La barra de progreso se mide contra esto.
    pub audio_duration_ms: i64,
    /// Inicio del clip, en milisegundos.
    pub from_ms: i64,
    /// Fin del clip, en milisegundos.
    pub to_ms: i64,
    /// BPM del tema, para el latido de la nota.
    pub bpm: Option<u32>,
    /// Metadatos documentales para la ficha.
    pub meta: &'a Meta,
    /// Portada embebida, tal cual. Se decodifica una sola vez.
    pub artwork: Option<&'a [u8]>,
    /// Imagen del disco editorial; si falta, la familia no dibuja el disco.
    pub badge: Option<&'a [u8]>,
    /// Logotipo superior de Editorial; si falta, se usa el oficial.
    pub logo: Option<&'a [u8]>,
    /// Picos de onda ya analizados (p. ej. los de la sesión de la ventana).
    /// `None` = analizar el audio aquí, como siempre.
    pub peaks: Option<&'a [f32]>,
    /// Capas y fuentes de la plantilla.
    pub skin: &'a Skin,
    /// Si se activa durante el render, el archivo a medias se borra y se aborta.
    pub cancel: Option<&'a AtomicBool>,
    /// Se invoca con (fotogramas hechos, total) para alimentar una barra.
    pub progress: Option<&'a (dyn Fn(u64, u64) + Sync)>,
    pub out: &'a Path,
}

/// Resultado de una exportación.
#[derive(Debug, Clone)]
pub struct RenderStats {
    pub frames: u64,
    pub elapsed_s: f64,
    /// Milisegundos acumulados componiendo fotogramas en el bucle.
    pub compose_ms: f64,
    /// Milisegundos acumulados escribiendo fotogramas al pipe de FFmpeg.
    /// El resto de `elapsed_s` es encode de x264 y espera del proceso.
    pub write_ms: f64,
    /// Degradaciones detectadas al componer (capas que no se pudieron
    /// dibujar, onda sin analizar). El video salió, pero hay que decir qué
    /// le falta.
    pub warnings: Vec<String>,
}

impl RenderStats {
    /// Fotogramas por segundo de render.
    pub fn fps(&self) -> f64 {
        if self.elapsed_s <= 0.0 {
            return 0.0;
        }
        self.frames as f64 / self.elapsed_s
    }
}

/// Parámetros visuales resueltos desde los valores por defecto del manifiesto.
pub struct ManifestLook {
    pub ficha: FichaLevel,
    pub breathe: bool,
    pub look: Look,
    pub lyric_font: crate::LyricFont,
    /// Familia de la letra para los roles destacados (título/artista).
    pub title_font: crate::LyricFont,
    /// Familia de los metadatos de la ficha.
    pub meta_font: crate::LyricFont,
    /// Familia de los tiempos y controles pequeños.
    pub ui_font: crate::LyricFont,
    /// Modalidad de resaltado de la línea activa.
    pub highlight: HighlightMode,
    pub artwork_focus_x: f32,
    pub artwork_focus_y: f32,
    pub artwork_zoom: f32,
    pub artwork_fit: ArtworkFit,
    pub gradient: GradientStyle,
    pub editorial: EditorialStyle,
    pub meta_overrides: MetaOverrides,
    /// Desplazamiento del grupo de pista, en fracción del lienzo.
    pub meta_offset_x: f32,
    pub meta_offset_y: f32,
    pub lyric_layout: LyricLayout,
    pub end_screen: EndScreenStyle,
}

/// Resuelve ficha/portada/estilo/paleta/subrayado/tipografía del manifiesto.
///
/// **Un solo punto de decisión.** `render` y `preview` (CLI y ventana) usan
/// esta función: si cada puerta resolviera por su cuenta, el preview mostraría
/// una cosa y el video saldría con otra.
pub fn manifest_look(template: &Template) -> ManifestLook {
    // El fallback es el mismo que el de la app (`Params::default().font`).
    // Antes era `None`, que caía a Sniglet: la CLI y la ventana producían
    // videos con distinta tipografía para el mismo proyecto.
    let font = template
        .param_default("font")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("lilita_one");
    // Cada rol puede declarar su propia familia. Si no lo hace, hereda la de
    // la letra: así las plantillas chicha y los proyectos viejos no cambian.
    let role_font = |key: &str| {
        template
            .param_default(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(font)
    };
    let number = |key: &str, fallback: f32| {
        template
            .param_default(key)
            .and_then(|v| v.as_f64())
            .map(|v| v as f32)
            .unwrap_or(fallback)
    };
    let text = |key: &str, fallback: &str| -> String {
        template
            .param_default(key)
            .and_then(|v| v.as_str())
            .unwrap_or(fallback)
            .to_string()
    };
    let color = |key: &str| -> Option<String> {
        template
            .param_default(key)
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|value| !value.is_empty() && !value.eq_ignore_ascii_case("auto"))
            .map(str::to_string)
    };
    let flag = |key: &str, fallback: bool| {
        template
            .param_default(key)
            .and_then(|v| v.as_bool())
            .unwrap_or(fallback)
    };
    let editorial_id = text("editorial_palette", "referencia");
    let editorial_preset = editorial_palette(&editorial_id);
    let editorial_manual = editorial_id == "manual";
    let editorial = EditorialStyle {
        background: if editorial_manual {
            color("editorial_bg").unwrap_or_else(|| editorial_preset.background.to_string())
        } else {
            editorial_preset.background.to_string()
        },
        support: if editorial_manual {
            color("editorial_support").unwrap_or_else(|| editorial_preset.support.to_string())
        } else {
            editorial_preset.support.to_string()
        },
        accent: if editorial_manual {
            color("editorial_accent").unwrap_or_else(|| editorial_preset.accent.to_string())
        } else {
            editorial_preset.accent.to_string()
        },
        show_artist: flag("editorial_show_artist", true),
        photo_text_enabled: flag("photo_text_enabled", false),
        photo_text: {
            let value = text("editorial_photo_text", "");
            let value = value.trim();
            (!value.is_empty()).then(|| value.to_string())
        },
        photo_text_color: color("photo_text_color"),
        photo_text_offset_x: number("photo_text_offset_x", 0.0).clamp(-1.0, 1.0),
        photo_text_offset_y: number("photo_text_offset_y", 0.0).clamp(-1.0, 1.0),
        show_cover: flag("editorial_show_cover", true),
        cover_scale: number("editorial_cover_scale", 1.0).clamp(0.6, 1.4),
        cover_x: number(
            "editorial_cover_x",
            template
                .region("cover")
                .map(|region| region.x + region.w / 2.0)
                .unwrap_or(0.4375),
        )
        .clamp(0.0, 1.0),
        cover_y: number(
            "editorial_cover_y",
            template
                .region("cover")
                .map(|region| region.y + region.h / 2.0)
                .unwrap_or(0.2475),
        )
        .clamp(0.0, 1.0),
        show_logo: flag("editorial_show_logo", true),
        logo_scale: number("editorial_logo_scale", 1.0).clamp(0.5, 1.4),
        logo_x: number(
            "editorial_logo_x",
            template
                .region("logo")
                .map(|region| region.x + region.w / 2.0)
                .unwrap_or(0.11),
        )
        .clamp(0.0, 1.0),
        logo_y: number(
            "editorial_logo_y",
            template
                .region("logo")
                .map(|region| region.y + region.h / 2.0)
                .unwrap_or(0.08),
        )
        .clamp(0.0, 1.0),
        lyric_offset: number("editorial_lyric_offset", 0.0).clamp(-0.4, 0.4),
        title_scale: number("editorial_title_scale", 1.0).clamp(0.6, 1.6),
        artist_scale: number("editorial_artist_scale", 1.0).clamp(0.6, 1.6),
        timeline_scale: number("editorial_timeline_scale", 1.0).clamp(0.6, 1.6),
        meta_scales: [
            number("editorial_meta_album", 1.0).clamp(0.6, 1.6),
            number("editorial_meta_label", 1.0).clamp(0.6, 1.6),
            number("editorial_meta_year", 1.0).clamp(0.6, 1.6),
        ],
        meta_group_scale: number("meta_group_scale", 1.0).clamp(0.8, 2.0),
    };
    let mut lyric_layout = if matches!(
        template.backdrop,
        kumbia_core::BackdropMode::Gradient | kumbia_core::BackdropMode::Editorial
    ) {
        LyricLayout {
            scale: number("lyric_size", 1.0).clamp(0.6, 1.6),
            weight: LyricWeight::parse(&text("lyric_weight", "normal")),
            color: color("lyric_color"),
            next_color: color("lyric_next_color"),
            align: match text("lyric_align", "center").as_str() {
                "left" => kumbia_core::TextAlign::Left,
                "right" => kumbia_core::TextAlign::Right,
                _ => kumbia_core::TextAlign::Center,
            },
            line_height: number("lyric_line_height", 1.0).clamp(0.8, 1.4),
            lines: number("lyric_lines", 3.0).round().clamp(1.0, 3.0) as u8,
            gap: number("lyric_gap", 1.0).clamp(0.5, 2.0),
            tracking: number("lyric_tracking", -1.0).clamp(-6.0, 6.0),
        }
    } else {
        // La tipografía a medida es de las familias Gradiente y Editorial: las
        // plantillas chicha conservan su composición de siempre.
        LyricLayout::default()
    };
    if template.backdrop == kumbia_core::BackdropMode::Editorial && lyric_layout.color.is_none() {
        // El acento es el color natural de la letra en la familia Editorial;
        // el control de color de letra sigue pudiendo pisarlo.
        lyric_layout.color = Some(editorial.accent.clone());
    }

    let defaults = EndScreenStyle::default();
    let vertical = template.format.height > template.format.width;
    let tiktok_enabled = vertical && flag("tiktok_end_screen_enabled", false);
    let kind = if tiktok_enabled {
        EndScreenKind::Tiktok
    } else {
        EndScreenKind::Youtube
    };
    let youtube_enabled = flag("end_screen_enabled", false);
    let duration_ms = if tiktok_enabled {
        (number("tiktok_end_screen_duration", 6.0).clamp(2.0, 20.0) * 1000.0).round() as i64
    } else {
        (number("end_screen_duration", 6.0).clamp(2.0, 20.0) * 1000.0).round() as i64
    };
    let end_screen = EndScreenStyle {
        enabled: youtube_enabled || tiktok_enabled,
        kind,
        duration_ms,
        audio_fade: flag("end_screen_audio_fade", true),
        transition: EndTransition::parse(&text("end_screen_transition", "fade")),
        message: if tiktok_enabled {
            "@Kumbia_Sound".into()
        } else {
            text("end_screen_message", &defaults.message)
        },
        cta: if tiktok_enabled {
            "Sígueme en YouTube".into()
        } else {
            text("end_screen_cta", &defaults.cta)
        },
        show_logo: flag("end_screen_show_logo", true),
        show_message: flag("end_screen_show_message", true),
        show_cta: flag("end_screen_show_cta", true),
        show_zones: flag("end_screen_show_zones", true),
        show_subscribe_video: flag("end_screen_show_subscribe_video", true),
        background: color("end_screen_bg").unwrap_or(defaults.background),
        text: color("end_screen_text").unwrap_or(defaults.text),
        accent: color("end_screen_accent").unwrap_or(defaults.accent),
        video_label: text("end_screen_video_label", &defaults.video_label),
        playlist_label: text("end_screen_playlist_label", &defaults.playlist_label),
    };

    ManifestLook {
        ficha: FichaLevel::parse(template.param_default("ficha").and_then(|v| v.as_str())),
        breathe: matches!(
            template.param_default("artwork").and_then(|v| v.as_str()),
            Some("breathe")
        ),
        look: Look::from_ids(
            template
                .param_default("lyric_style")
                .and_then(|v| v.as_str())
                .unwrap_or("gradient"),
            template
                .param_default("palette")
                .and_then(|v| v.as_str())
                .unwrap_or("chicha"),
            template
                .param_default("underline")
                .and_then(|v| v.as_str())
                .unwrap_or("brush"),
        ),
        lyric_font: crate::resolve_lyric_font(Some(font)),
        title_font: crate::resolve_lyric_font(Some(role_font("font_title"))),
        meta_font: crate::resolve_lyric_font(Some(role_font("font_meta"))),
        ui_font: crate::resolve_lyric_font(Some(role_font("font_ui"))),
        highlight: HighlightMode::parse(&text("highlight", "wipe")),
        artwork_focus_x: number("artwork_focus_x", 0.5).clamp(0.0, 1.0),
        artwork_focus_y: number("artwork_focus_y", 0.5).clamp(0.0, 1.0),
        artwork_zoom: number("artwork_zoom", 1.0).clamp(1.0, 3.0),
        artwork_fit: ArtworkFit::parse(
            template
                .param_default("artwork_fit")
                .and_then(|v| v.as_str()),
        ),
        gradient: GradientStyle {
            palette: text("backdrop_palette", "auto"),
            color: color("backdrop_color"),
            glow: color("backdrop_glow"),
            intensity: number("backdrop_intensity", 0.6).clamp(0.15, 1.0),
            direction: GradientDirection::parse(&text("backdrop_direction", "diagonal")),
        },
        editorial,
        meta_overrides: template
            .param_default("meta_overrides")
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default(),
        meta_offset_x: number("meta_group_x", 0.0).clamp(-0.5, 0.5),
        meta_offset_y: number("meta_group_y", 0.0).clamp(-0.5, 0.5),
        lyric_layout,
        end_screen,
    }
}

/// Construye el [`Renderer`] desde un [`ManifestLook`] ya resuelto.
///
/// Es **la única cadena** `ManifestLook → Renderer`: la comparten la
/// exportación (pipeline), la ventana y el preview de la CLI. Antes cada
/// puerta repetía ~17 llamadas `with_*` y ya habían divergido (la CLI
/// pasaba la portada como insignia y sin logo; la ventana resolvía ambos
/// por separado). Las diferencias legítimas entran como parámetros
/// (`badge`, `logo`, `peaks`, `end_screen_start_ms`), no como atajos.
#[allow(clippy::too_many_arguments)]
pub fn renderer_from_look(
    skin: &Skin,
    spec: &RenderSpec,
    template: &Template,
    doc: &LyricDoc,
    duration_ms: i64,
    meta: &Meta,
    bpm: Option<u32>,
    look: &ManifestLook,
    artwork: Option<&[u8]>,
    badge: Option<&[u8]>,
    logo: Option<&[u8]>,
    peaks: &[f32],
    end_screen_start_ms: i64,
) -> Result<Renderer, RenderError> {
    let mut renderer = Renderer::new(
        skin.fonts_for_roles(&[
            &look.lyric_font,
            &look.title_font,
            &look.meta_font,
            &look.ui_font,
        ]),
        spec.clone(),
        template,
        doc,
        duration_ms,
        skin,
    )?
    .with_bpm(bpm)
    .with_lyric_font(look.lyric_font.clone())
    .with_cinematic_fonts(
        look.title_font.clone(),
        look.meta_font.clone(),
        look.ui_font.clone(),
    )
    .with_options(look.ficha, look.breathe)
    .with_look(look.look)
    .with_highlight(look.highlight)
    .with_artwork_fit(look.artwork_fit)
    .with_artwork_framing(
        look.artwork_focus_x,
        look.artwork_focus_y,
        look.artwork_zoom,
    )
    .with_gradient(look.gradient.clone())
    .with_editorial(look.editorial.clone())
    .with_editorial_logo(logo)
    .with_lyric_layout(look.lyric_layout.clone())
    .with_meta_offset(look.meta_offset_x, look.meta_offset_y)
    .with_meta_overrides(look.meta_overrides.clone())
    .with_media(meta, artwork, badge)
    .with_end_screen(look.end_screen.clone(), end_screen_start_ms);
    if !peaks.is_empty() {
        renderer = renderer.with_waveform(peaks.to_vec());
    }
    Ok(renderer)
}

/// Ruta gestionada por la app para FFmpeg: `%LOCALAPPDATA%\Lyric Maker\bin\ffmpeg.exe`.
///
/// Vive en los datos del usuario, no en la carpeta de instalación, para que
/// sobreviva a las actualizaciones y no exija permisos de administrador.
pub fn managed_ffmpeg_path() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .map(|base| managed_ffmpeg_path_in(&base))
}

fn managed_ffmpeg_path_in(local_appdata: &std::path::Path) -> std::path::PathBuf {
    local_appdata
        .join("Lyric Maker")
        .join("bin")
        .join("ffmpeg.exe")
}

/// Ruta de la copia gestionada por la versión anterior (`Editor de Video
/// Kumbia`). Se reutiliza para no obligar a descargar FFmpeg otra vez tras el
/// rename.
fn legacy_managed_ffmpeg_path_in(local_appdata: &std::path::Path) -> std::path::PathBuf {
    local_appdata
        .join("Editor de Video Kumbia")
        .join("bin")
        .join("ffmpeg.exe")
}

fn legacy_managed_ffmpeg_path() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .map(|base| legacy_managed_ffmpeg_path_in(&base))
}

/// Oculta la ventana de consola de un subproceso en Windows.
///
/// La app es una ventana GUI: sin este flag, Windows abre una consola negra
/// cada vez que se lanza FFmpeg (análisis de onda, exportación) o PowerShell.
pub fn hide_console_window(command: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Ruta del binario `ffmpeg`.
///
/// Orden de búsqueda: `KUMBIA_FFMPEG`, el FFmpeg empaquetado junto al
/// ejecutable (compatibilidad con instalaciones viejas), la copia gestionada en
/// datos de usuario, la copia de la versión anterior y, por último, el `ffmpeg`
/// del PATH.
pub fn ffmpeg_binary() -> std::path::PathBuf {
    if let Some(path) = std::env::var_os("KUMBIA_FFMPEG").map(std::path::PathBuf::from) {
        if path.is_file() {
            return path;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for candidate in [dir.join("ffmpeg.exe"), dir.join("bin").join("ffmpeg.exe")] {
                if candidate.exists() {
                    return candidate;
                }
            }
        }
    }
    if let Some(managed) = managed_ffmpeg_path() {
        if managed.is_file() {
            return managed;
        }
    }
    if let Some(legacy) = legacy_managed_ffmpeg_path() {
        if legacy.is_file() {
            return legacy;
        }
    }
    std::path::PathBuf::from("ffmpeg")
}

/// Compone y exporta el rango pedido.
pub fn render(job: &RenderJob<'_>) -> Result<RenderStats, RenderError> {
    if job.to_ms <= job.from_ms {
        return Err(RenderError::InvalidRange {
            from: job.from_ms,
            to: job.to_ms,
        });
    }
    if !job.audio.exists() {
        return Err(RenderError::AudioMissing(job.audio.display().to_string()));
    }

    let fps = job.spec.fps.clamp(1, 240);
    let look = manifest_look(job.template);
    let vertical = job.spec.height > job.spec.width;
    let appended_end = vertical && look.end_screen.enabled;
    let gap_ms = if appended_end { 1_000 } else { 0 };
    let end_start_ms = if appended_end {
        job.to_ms + gap_ms
    } else {
        job.to_ms - look.end_screen.duration_ms
    };
    let render_to_ms = if appended_end {
        end_start_ms + look.end_screen.duration_ms
    } else {
        job.to_ms
    };
    let frames = ((render_to_ms - job.from_ms) as i128 * fps as i128 / 1000) as u64;
    if frames == 0 {
        return Err(RenderError::InvalidRange {
            from: job.from_ms,
            to: job.to_ms,
        });
    }

    // La onda se analiza una sola vez por render, no por fotograma —salvo
    // que el llamador ya la tenga (la ventana la analiza al abrir). Si falla,
    // el video sale sin barra: se avisa en vez de tragárselo.
    let mut warnings = Vec::new();
    let peaks: Vec<f32> = match job.peaks {
        Some(peaks) => peaks.to_vec(),
        None => match crate::waveform::analyze(job.audio, 220) {
            Ok(peaks) => peaks,
            Err(_) => {
                warnings.push(
                    "no se pudo analizar el audio: la barra de progreso sale sin onda".to_string(),
                );
                Vec::new()
            }
        },
    };
    let mut renderer = renderer_from_look(
        job.skin,
        &job.spec,
        job.template,
        job.lyrics,
        job.audio_duration_ms,
        job.meta,
        job.bpm,
        &look,
        job.artwork,
        job.badge,
        job.logo,
        &peaks,
        end_start_ms,
    )?;

    let from_s = job.from_ms as f64 / 1000.0;
    let clip_s = (job.to_ms - job.from_ms) as f64 / 1000.0;
    let gap_s = gap_ms as f64 / 1000.0;
    let audio_s = clip_s + gap_s;
    let total_s = (render_to_ms - job.from_ms) as f64 / 1000.0;
    let fade_s = if look.end_screen.enabled && look.end_screen.audio_fade {
        if appended_end {
            gap_s
        } else {
            (look.end_screen.duration_ms as f64 / 1000.0).min(clip_s)
        }
    } else {
        0.0
    };
    let fade_start = if appended_end {
        clip_s
    } else {
        (clip_s - fade_s).max(0.0)
    };
    let afade = (fade_s > 0.0)
        .then(|| format!("afade=t=out:st={:.3}:d={:.3}", fade_start.max(0.0), fade_s));

    let mut args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgba".into(),
        "-s".into(),
        format!("{}x{}", job.spec.width, job.spec.height),
        "-r".into(),
        fps.to_string(),
        "-i".into(),
        "-".into(),
        "-ss".into(),
        format!("{from_s:.3}"),
        "-t".into(),
        format!("{audio_s:.3}"),
        "-i".into(),
        job.audio.display().to_string(),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        X264_PRESET.into(),
        "-crf".into(),
        job.spec.crf.to_string(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-movflags".into(),
        "+faststart".into(),
        "-t".into(),
        format!("{total_s:.3}"),
    ];
    let mut audio_filters: Vec<String> = Vec::new();
    if let Some(filter) = &afade {
        audio_filters.push(filter.clone());
    }
    if appended_end {
        audio_filters.push(format!(
            "apad=pad_dur={:.3}",
            look.end_screen.duration_ms as f64 / 1000.0
        ));
    }
    if !audio_filters.is_empty() {
        args.push("-af".into());
        args.push(audio_filters.join(","));
    }

    // Video del cierre: la animación original de suscripción (YouTube) o el
    // cierre vertical renderizado con HyperFrames (TikTok). Se superpone sobre
    // los fotogramas ya compuestos, así el preview y el MP4 comparten base.
    let end_start_s = (end_start_ms - job.from_ms) as f64 / 1000.0;
    let end_duration_s = look.end_screen.duration_ms as f64 / 1000.0;
    let mut end_video: Option<(std::path::PathBuf, Option<&'static str>)> = None;
    let mut end_filter: Option<String> = None;
    if look.end_screen.enabled {
        let out_w = job.spec.width as f32;
        let out_h = job.spec.height as f32;
        match look.end_screen.kind {
            EndScreenKind::Tiktok => {
                if let Ok(path) = crate::end_screen_assets::tiktok_path() {
                    end_video = Some((path, None));
                    end_filter = Some(format!(
                        "[2:v]scale={out_w:.0}:{out_h:.0},trim=duration={end_duration_s:.3},setpts=PTS-STARTPTS,tpad=stop_mode=clone:stop_duration={end_duration_s:.3},setpts=PTS+{end_start_s:.3}/TB[fin];\
                         [0:v][fin]overlay=0:0:enable='between(t,{end_start_s:.3},{:.3})'[vout]",
                        end_start_s + end_duration_s
                    ));
                } else {
                    warnings.push(
                        "no se pudo preparar el cierre de TikTok; queda el fondo estático".into(),
                    );
                }
            }
            EndScreenKind::Youtube => {
                if look.end_screen.show_subscribe_video {
                    if let Ok(path) = crate::end_screen_assets::subscribe_path() {
                        // El WebM usa alpha VP9 (`alpha_mode=1`): sin `-c:v libvpx-vp9`
                        // FFmpeg descarta el canal alfa y pinta un rectángulo negro.
                        end_video = Some((path, Some("libvpx-vp9")));
                        end_filter = Some(build_subscribe_filter(
                            out_w,
                            out_h,
                            vertical,
                            end_start_s,
                            end_duration_s,
                            look.end_screen.transition,
                        ));
                    } else {
                        warnings.push(
                            "no se pudo preparar la animación de suscripción; el cierre sale sin ella"
                                .into(),
                        );
                    }
                }
            }
        }
    }
    if let Some((path, codec)) = &end_video {
        // El input debe quedar junto a los demás inputs, antes de -af y de
        // -filter_complex: FFmpeg interpreta lo contrario como opción de salida.
        let audio_path = job.audio.display().to_string();
        insert_end_video_input(&mut args, &audio_path, path, *codec);
    }
    if let Some(filter) = &end_filter {
        args.push("-filter_complex".into());
        args.push(filter.clone());
        args.push("-map".into());
        args.push("[vout]".into());
        args.push("-map".into());
        args.push("1:a".into());
    }

    args.extend(
        ["-c:a", "aac", "-b:a", "192k", "-shortest", "--"]
            .iter()
            .map(|value| value.to_string()),
    );
    // FFmpeg escribe a un temporal hermano y solo al terminar bien se
    // renombra sobre el destino: cancelar o fallar no destruye un MP4
    // bueno que ya existiera en esa ruta (antes, `-y` lo truncaba al abrir).
    let tmp_out = crate::atomic_write::unique_temp_path(job.out);
    args.push(tmp_out.display().to_string());

    let mut command = Command::new(crate::ffmpeg_binary());
    command
        .args(args)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped());
    crate::hide_console_window(&mut command);
    let mut child = command.spawn().map_err(|_| RenderError::FfmpegMissing)?;

    let mut stdin = child.stdin.take().ok_or(RenderError::FfmpegMissing)?;
    // El stderr de FFmpeg se drena en un hilo aparte. Si nadie lo lee y el
    // proceso escribe más de lo que cabe en el pipe (un audio problemático
    // que emite un error por paquete), se bloquea escribiendo, deja de leer
    // stdin y el export queda colgado para siempre — con la cancelación
    // atendiendo solo cada 24 fotogramas, ni siquiera Cancelar lo rescataba.
    let stderr_thread = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    });

    let start = Instant::now();
    // Instrumentación por tramo (compose vs pipe): sin ella no se puede
    // saber qué manda en cada equipo. El resto de `elapsed_s` es encode.

    // Productor/consumidor: un hilo compone y este escribe al pipe. La
    // medición por tramos mostró que componer es ~85 % del tiempo en la
    // laptop de desarrollo; sin solape, pipe y x264 esperan ociosos. El
    // canal acotado (2 fotogramas) limita la memoria extra a dos rasters
    // y la entrega sigue siendo estrictamente en orden.
    // Bucle serial medido: un productor en hilo aparte se probó y empeoró
    // (2,3 s frente a 1,9 s en esta laptop): x264 ya paraleliza el encode y
    // el hilo extra solo compite por cores, además de clonar cada raster.
    // La instrumentación por tramos queda para decidir con datos en cada
    // equipo (ver `compose_ms`/`write_ms` en las estadísticas).
    let mut written: u64 = 0;
    let mut cancelled = false;
    let mut compose_acc = Duration::ZERO;
    let mut write_acc = Duration::ZERO;

    for i in 0..frames {
        if i % 24 == 0 {
            if let Some(flag) = job.cancel {
                if flag.load(Ordering::Relaxed) {
                    cancelled = true;
                    break;
                }
            }
            if let Some(report) = job.progress {
                report(i, frames);
            }
        }

        let t = job.from_ms + (i as i128 * 1000 / fps as i128) as i64;
        let started = Instant::now();
        let raster = renderer.compose(t);
        compose_acc += started.elapsed();
        let started = Instant::now();
        if stdin.write_all(raster.data()).is_err() {
            break;
        }
        write_acc += started.elapsed();
        written += 1;
    }
    warnings.extend(renderer.take_warnings());

    drop(stdin);
    // Cancelar no espera el flush de x264: el archivo se descarta igual, y
    // matar el proceso devuelve el control casi al instante.
    if cancelled {
        let _ = child.kill();
    }

    let output = child
        .wait_with_output()
        .map_err(|e| RenderError::FfmpegFailed(e.to_string()))?;
    let stderr = stderr_thread
        .and_then(|t| t.join().ok())
        .unwrap_or_default();

    if cancelled {
        remove_partial(&tmp_out);
        return Err(RenderError::Cancelled);
    }

    if !output.status.success() {
        // Un MP4 a medias que no se reproduce es peor que ningún archivo:
        // en todo camino de error se limpia el temporal (el destino, si
        // tenía un video bueno previo, queda intacto).
        remove_partial(&tmp_out);
        return Err(RenderError::FfmpegFailed(
            String::from_utf8_lossy(&stderr).trim().to_string(),
        ));
    }

    if let Err(e) = std::fs::rename(&tmp_out, job.out) {
        remove_partial(&tmp_out);
        return Err(RenderError::Asset(format!(
            "no se pudo guardar el video en {}: {e}",
            job.out.display()
        )));
    }

    if let Some(report) = job.progress {
        report(written, frames);
    }

    // Las degradaciones del compositor se reportan, no se tragan.

    Ok(RenderStats {
        frames: written,
        elapsed_s: start.elapsed().as_secs_f64(),
        compose_ms: compose_acc.as_secs_f64() * 1000.0,
        write_ms: write_acc.as_secs_f64() * 1000.0,
        warnings,
    })
}

/// Todo lo necesario para exportar una rockola: el proyecto (con su audio
/// maestro ya pegado), la plantilla sin letra y las imágenes ya leídas por
/// segmento y por cue, en el mismo orden del proyecto.
pub struct RockolaJob<'a> {
    pub audio: &'a Path,
    pub project: &'a RockolaProject,
    pub template: &'a Template,
    pub skin: &'a Skin,
    /// Portada por segmento (`artwork_path` leído), en orden.
    pub segment_artworks: Vec<Option<Vec<u8>>>,
    /// Foto de artista por segmento, en orden.
    pub segment_photos: Vec<Option<Vec<u8>>>,
    /// Imagen por cue de foto, en orden.
    pub cue_images: Vec<Vec<u8>>,
    pub from_ms: i64,
    pub to_ms: i64,
    pub cancel: Option<&'a AtomicBool>,
    pub progress: Option<&'a (dyn Fn(u64, u64) + Sync)>,
    pub out: &'a Path,
}

/// Compone y exporta el rango pedido de una rockola.
///
/// Es el mismo grafo que [`render`] (fotogramas RGBA por stdin + un solo
/// audio), pero la letra se fusiona de los segmentos y el fotograma lo
/// compone la rama rockola del renderer. Sin pantalla final: la plantilla
/// R-B no la declara.
pub fn render_rockola(job: &RockolaJob) -> Result<RenderStats, RenderError> {
    job.project
        .validate()
        .map_err(RenderError::InvalidProject)?;
    if job.to_ms <= job.from_ms {
        return Err(RenderError::InvalidRange {
            from: job.from_ms,
            to: job.to_ms,
        });
    }
    if !job.audio.exists() {
        return Err(RenderError::AudioMissing(job.audio.display().to_string()));
    }
    let project = job.project;
    let spec = project.render.clone();
    let fps = spec.fps.clamp(1, 240);
    let duration_ms = project.audio.duration_ms;
    let frames = ((job.to_ms - job.from_ms) as i128 * fps as i128 / 1000) as u64;
    if frames == 0 {
        return Err(RenderError::InvalidRange {
            from: job.from_ms,
            to: job.to_ms,
        });
    }

    let look = manifest_look(job.template);
    let doc = project.merged_lyrics();
    let meta = project
        .segments
        .first()
        .map(|s| s.meta.clone())
        .unwrap_or_default();
    let mut renderer = renderer_from_look(
        job.skin,
        &spec,
        job.template,
        &doc,
        duration_ms,
        &meta,
        None,
        &look,
        None,
        None,
        None,
        &[],
        duration_ms,
    )?;
    let seg_views: Vec<RockolaSegmentView> = project
        .segments
        .iter()
        .map(|s| RockolaSegmentView {
            start_ms: s.start_ms,
            end_ms: s.end_ms,
            title: s.meta.title.clone(),
            artist: s.meta.artist.clone(),
            album: s.meta.album.clone(),
            year: s.meta.year,
            lyrics: s
                .lyric_lines
                .iter()
                .filter(|line| !line.blank)
                .map(|line| line.text.trim().to_string())
                .filter(|line| !line.is_empty())
                .collect(),
        })
        .collect();
    let cue_views: Vec<RockolaCueView> = project
        .photo_cues
        .iter()
        .map(|c| RockolaCueView {
            start_ms: c.start_ms,
            end_ms: c.end_ms,
            caption: c.caption.clone(),
        })
        .collect();
    let fade_ms = job
        .template
        .param_default("rockola_fade_ms")
        .and_then(|v| v.as_f64())
        .unwrap_or(600.0) as i64;
    renderer = renderer.with_rockola(
        seg_views,
        cue_views,
        job.segment_artworks.clone(),
        job.segment_photos.clone(),
        job.cue_images.clone(),
        fade_ms,
    );

    let from_s = job.from_ms as f64 / 1000.0;
    let clip_s = (job.to_ms - job.from_ms) as f64 / 1000.0;
    let args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-y".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgba".into(),
        "-s".into(),
        format!("{}x{}", spec.width, spec.height),
        "-r".into(),
        fps.to_string(),
        "-i".into(),
        "-".into(),
        "-ss".into(),
        format!("{from_s:.3}"),
        "-t".into(),
        format!("{clip_s:.3}"),
        "-i".into(),
        job.audio.display().to_string(),
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        X264_PRESET.into(),
        "-crf".into(),
        spec.crf.to_string(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-movflags".into(),
        "+faststart".into(),
        "-t".into(),
        format!("{clip_s:.3}"),
        "-c:a".into(),
        "aac".into(),
        "-b:a".into(),
        "192k".into(),
        "-shortest".into(),
        "--".into(),
    ];
    let tmp_out = crate::atomic_write::unique_temp_path(job.out);
    let mut args = args;
    args.push(tmp_out.display().to_string());

    let mut command = Command::new(crate::ffmpeg_binary());
    command
        .args(args)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped());
    crate::hide_console_window(&mut command);
    let mut child = command.spawn().map_err(|_| RenderError::FfmpegMissing)?;
    let mut stdin = child.stdin.take().ok_or(RenderError::FfmpegMissing)?;
    let stderr_thread = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = pipe.read_to_end(&mut buf);
            buf
        })
    });

    let start = Instant::now();
    let mut written: u64 = 0;
    let mut cancelled = false;
    let mut compose_acc = Duration::ZERO;
    let mut write_acc = Duration::ZERO;
    for i in 0..frames {
        if i % 24 == 0 {
            if let Some(flag) = job.cancel {
                if flag.load(Ordering::Relaxed) {
                    cancelled = true;
                    break;
                }
            }
            if let Some(report) = job.progress {
                report(i, frames);
            }
        }
        let t = job.from_ms + (i as i128 * 1000 / fps as i128) as i64;
        let started = Instant::now();
        let raster = renderer.compose(t);
        compose_acc += started.elapsed();
        let started = Instant::now();
        if stdin.write_all(raster.data()).is_err() {
            break;
        }
        write_acc += started.elapsed();
        written += 1;
    }
    let warnings = renderer.take_warnings();
    drop(stdin);
    if cancelled {
        let _ = child.kill();
    }
    let output = child
        .wait_with_output()
        .map_err(|e| RenderError::FfmpegFailed(e.to_string()))?;
    let stderr = stderr_thread
        .and_then(|t| t.join().ok())
        .unwrap_or_default();
    if cancelled {
        remove_partial(&tmp_out);
        return Err(RenderError::Cancelled);
    }
    if !output.status.success() {
        remove_partial(&tmp_out);
        return Err(RenderError::FfmpegFailed(
            String::from_utf8_lossy(&stderr).trim().to_string(),
        ));
    }
    std::fs::rename(&tmp_out, job.out).map_err(|e| {
        RenderError::Asset(format!(
            "no se pudo guardar el video en {}: {e}",
            job.out.display()
        ))
    })?;

    Ok(RenderStats {
        frames: written,
        elapsed_s: start.elapsed().as_secs_f64(),
        compose_ms: compose_acc.as_secs_f64() * 1000.0,
        write_ms: write_acc.as_secs_f64() * 1000.0,
        warnings,
    })
}

/// Duración real de `Animación Suscribirse.webm` (entrada, clic y salida cinética).
const SUBSCRIBE_DURATION_S: f64 = 3.34;

/// Construye el grafo de overlay para el WebM de suscripción de YouTube.
/// Reproduce la animación completa sin recorte temporal y usa `eof_action=pass`
/// para dejar limpio el fondo estático al finalizar.
fn build_subscribe_filter(
    out_w: f32,
    out_h: f32,
    vertical: bool,
    end_start_s: f64,
    end_duration_s: f64,
    transition: EndTransition,
) -> String {
    let card_w = if vertical { out_w * 0.80 } else { out_w * 0.44 };
    // Incluye y=790..1030 del lienzo 1080p para capturar también el cursor manual inferior.
    let card_h = card_w * 240.0 / 1040.0;
    let card_x = (out_w - card_w) / 2.0;
    let card_y = if vertical { out_h * 0.76 } else { out_h * 0.65 };
    let sub_delay = if matches!(transition, EndTransition::Fade) && end_duration_s >= 3.8 {
        0.40
    } else {
        0.0
    };
    let sub_start_s = end_start_s + sub_delay;
    let sub_end_s = (sub_start_s + SUBSCRIBE_DURATION_S).min(end_start_s + end_duration_s);
    format!(
        "[2:v]crop=1040:240:440:790,scale={card_w:.0}:{card_h:.0},setpts=PTS+{sub_start_s:.3}/TB[sub];\
         [0:v][sub]overlay={card_x:.0}:{card_y:.0}:eof_action=pass:enable='between(t,{sub_start_s:.3},{sub_end_s:.3})'[vout]"
    )
}

/// Inserta el video de cierre como tercer input justo después del audio, con
/// su decodificador explícito cuando el formato requiere alfa (`libvpx-vp9`).
fn insert_end_video_input(
    args: &mut Vec<String>,
    audio_path: &str,
    path: &Path,
    video_codec: Option<&str>,
) {
    let Some(pos) = args.iter().position(|arg| arg == audio_path) else {
        return;
    };
    args.insert(pos + 1, path.display().to_string());
    args.insert(pos + 1, "-i".into());
    if let Some(codec) = video_codec {
        args.insert(pos + 1, codec.into());
        args.insert(pos + 1, "-c:v".into());
    }
}

/// Borra el archivo a medias, con reintentos: en Windows, un antivirus o el
/// explorador con el archivo en vista pueden retenerlo un instante.
fn remove_partial(path: &Path) {
    for attempt in 0..3 {
        if std::fs::remove_file(path).is_ok() {
            return;
        }
        if attempt < 2 {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sin_binario_junto_al_ejecutable_se_usa_el_del_path() {
        // En pruebas no hay ffmpeg.exe junto al binario de test: manda el PATH
        // salvo que ya exista la copia gestionada en datos de usuario.
        let binary = ffmpeg_binary();
        let managed = managed_ffmpeg_path();
        let is_managed = managed.as_ref().is_some_and(|path| path == &binary);
        assert!(
            is_managed || binary.file_name().unwrap().to_string_lossy() == "ffmpeg",
            "ruta inesperada de FFmpeg: {binary:?}"
        );
    }

    #[test]
    fn la_copia_gestionada_vive_en_datos_del_usuario() {
        let base = std::path::Path::new(r"C:\Users\Ana\AppData\Local");
        assert_eq!(
            managed_ffmpeg_path_in(base),
            base.join("Lyric Maker").join("bin").join("ffmpeg.exe")
        );
        assert_eq!(
            legacy_managed_ffmpeg_path_in(base),
            base.join("Editor de Video Kumbia")
                .join("bin")
                .join("ffmpeg.exe")
        );
    }

    #[cfg(windows)]
    #[test]
    fn ocultar_la_consola_no_rompe_el_subproceso() {
        let mut command = Command::new("cmd.exe");
        command.args(["/C", "echo hola"]);
        hide_console_window(&mut command);
        let output = command.output().expect("cmd debe ejecutarse");
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).contains("hola"));
    }

    #[test]
    fn el_look_por_defecto_usa_la_misma_fuente_que_la_app() {
        // La ventana inyecta `font`; la CLI no. Si el fallback del manifiesto
        // no coincide con `Params::default().font`, el mismo proyecto produce
        // dos videos según la puerta.
        let template = crate::embedded_template("LYRICS_H_DER").unwrap();
        let look = manifest_look(&template);
        let app_default = crate::resolve_lyric_font(Some("sora"));
        assert_eq!(look.lyric_font.family, app_default.family);
        assert_eq!(look.lyric_font.weight, app_default.weight);
        assert_eq!(look.lyric_font.extra_bytes, app_default.extra_bytes);
    }

    #[test]
    fn cinematic_resuelve_cuatro_roles_tipograficos() {
        let template = crate::embedded_template("LYRICS_H_DER").unwrap();
        let look = manifest_look(&template);
        assert_eq!(look.lyric_font.family, "Sora");
        assert_eq!(look.title_font.family, "Space Grotesk");
        assert_eq!(look.meta_font.family, "Manrope");
        assert_eq!(look.ui_font.family, "DM Sans");
        assert_eq!(look.lyric_layout.weight, LyricWeight::Bold);
    }

    #[test]
    fn las_plantillas_sin_roles_heredan_la_fuente_de_la_letra() {
        let template = crate::embedded_template("EDITORIAL_H").unwrap();
        let look = manifest_look(&template);
        assert_eq!(look.title_font.family, look.lyric_font.family);
        assert_eq!(look.meta_font.family, look.lyric_font.family);
        assert_eq!(look.ui_font.family, look.lyric_font.family);
    }

    fn set_param(template: &mut kumbia_core::Template, key: &str, value: serde_json::Value) {
        template.params.insert(
            key.to_string(),
            kumbia_core::ParamSpec {
                kind: kumbia_core::template::ParamKind::Bool,
                default: value,
                label: key.to_string(),
            },
        );
    }

    #[test]
    fn tiktok_solo_activa_el_cierre_vertical() {
        let mut vertical = crate::embedded_template("LYRICS_V").unwrap();
        set_param(&mut vertical, "tiktok_end_screen_enabled", true.into());
        set_param(&mut vertical, "tiktok_end_screen_duration", 7.0.into());
        let look = manifest_look(&vertical);
        assert!(look.end_screen.enabled);
        assert_eq!(look.end_screen.kind, EndScreenKind::Tiktok);
        assert_eq!(look.end_screen.duration_ms, 7_000);

        let mut horizontal = crate::embedded_template("LYRICS_H_DER").unwrap();
        set_param(&mut horizontal, "tiktok_end_screen_enabled", true.into());
        set_param(&mut horizontal, "end_screen_enabled", true.into());
        let look = manifest_look(&horizontal);
        assert_eq!(look.end_screen.kind, EndScreenKind::Youtube);
    }

    #[test]
    fn suscripcion_usa_crop_completo_y_alpha_libvpx() {
        let filter = build_subscribe_filter(1080.0, 1920.0, true, 30.0, 6.0, EndTransition::Fade);
        assert!(filter.contains("crop=1040:240:440:790"));
        assert!(filter.contains("setpts=PTS+30.400/TB"));
        assert!(filter.contains("eof_action=pass:enable='between(t,30.400,33.740)'"));
        assert!(!filter.contains("trim="));
        assert!(!filter.contains("tpad="));

        let horizontal =
            build_subscribe_filter(1920.0, 1080.0, false, 10.0, 6.0, EndTransition::Fade);
        assert!(horizontal.contains("overlay=538:702"));

        let mut args = vec![
            "-i".to_string(),
            "audio.mp3".to_string(),
            "-c:v".to_string(),
            "libx264".to_string(),
        ];
        insert_end_video_input(
            &mut args,
            "audio.mp3",
            Path::new("sub.webm"),
            Some("libvpx-vp9"),
        );
        assert_eq!(
            args,
            vec![
                "-i",
                "audio.mp3",
                "-c:v",
                "libvpx-vp9",
                "-i",
                "sub.webm",
                "-c:v",
                "libx264",
            ]
        );
    }
}
